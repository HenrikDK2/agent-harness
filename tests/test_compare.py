"""`agent compare`: drawn things with planted changes, and what the command says about them."""

import contextlib
import fcntl
import functools
import hashlib
import http.server
import math
import os
import random
import re
import resource
import struct
import subprocess
import tempfile
import threading
import unittest
import urllib.request
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
AGENT = str(ROOT / "bin/agent")
W, H = 600, 800
# Drawn by the program that made the trial heads: a head by chance, whose eyes sit 3.3 % of its height lower in ours.
FACE = [str(ROOT / f"tests/pictures/face_{whose}.webp") for whose in ("theirs", "ours")]
# Another head by chance, seen from the front on a plain ground: a part of its jaw is sure, its nose is not.
JAW = [str(ROOT / f"tests/pictures/jaw_{whose}.webp") for whose in ("theirs", "ours")]
MEASURED = r"measured at \d+ % of the places on it and at \d+ % more only across an edge; the other \d+ % are NOT measured"
NOT_LOOKED = "WHETHER THERE IS A FACE WAS NOT LOOKED AT, a face in it is NOT measured: the face detector "


class Canvas:
    def __init__(self, w, h, colour):
        self.w, self.h = w, h
        self.rows = [bytearray(bytes(colour) * w) for _ in range(h)]

    def span(self, y, left, right, colour):
        left, right = max(0, int(round(left))), min(self.w, int(round(right)))
        if 0 <= y < self.h and right > left:
            self.rows[y][3 * left:3 * right] = bytes(colour) * (right - left)

    def rect(self, x, y, w, h, colour):
        for row in range(int(y), int(y + h)):
            self.span(row, x, x + w, colour)

    def ellipse(self, cx, cy, rx, ry, colour):
        for row in range(int(cy - ry), int(cy + ry) + 1):
            part = 1 - ((row + 0.5 - cy) / ry) ** 2
            if part > 0:
                self.span(row, cx - rx * math.sqrt(part), cx + rx * math.sqrt(part), colour)

    def times(self, by):
        """The same with so many pixels for each."""
        other = Canvas(self.w * by, self.h * by, (0, 0, 0))
        wide = [bytearray(b"".join(bytes(row[3 * x:3 * x + 3]) * by for x in range(self.w))) for row in self.rows]
        other.rows = [row for row in wide for _ in range(by)]
        return other

    def png(self, path):
        def chunk(name, data):
            return struct.pack(">I", len(data)) + name + data + struct.pack(">I", zlib.crc32(name + data))
        head = struct.pack(">IIBBBBB", self.w, self.h, 8, 2, 0, 0, 0)
        body = zlib.compress(b"".join(b"\0" + bytes(row) for row in self.rows), 1)
        Path(path).write_bytes(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", head) + chunk(b"IDAT", body) + chunk(b"IEND", b""))
        return str(path)


def webp(canvas, path):
    """A lossless WebP with nothing compressed: every byte of red, green and blue as a code of eight bits."""
    bits = []

    def put(value, count):
        bits.extend(value >> n & 1 for n in range(count))

    for value, count in [(canvas.w - 1, 14), (canvas.h - 1, 14), (0, 4), (0, 3)]:
        put(value, count)
    for symbols in (280, 256, 256):
        put(0, 1)
        put(12 - 4, 4)
        for length in (0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 1):
            put(length, 3)
        put(0, 1)
        bits.extend(1 if symbol < 256 else 0 for symbol in range(symbols))
    for value, count in [(1, 1), (0, 1), (1, 1), (255, 8), (1, 1), (0, 1), (0, 1), (0, 1)]:
        put(value, count)
    reversed_byte = [[n >> (7 - k) & 1 for k in range(8)] for n in range(256)]
    for row in canvas.rows:
        for x in range(canvas.w):
            red, green, blue = row[3 * x:3 * x + 3]
            bits.extend(reversed_byte[green])
            bits.extend(reversed_byte[red])
            bits.extend(reversed_byte[blue])
    data = bytearray([0x2f])
    for at in range(0, len(bits), 8):
        data.append(sum(bit << n for n, bit in enumerate(bits[at:at + 8])))
    body = b"WEBPVP8L" + struct.pack("<I", len(data)) + bytes(data) + bytes(len(data) % 2)
    Path(path).write_bytes(b"RIFF" + struct.pack("<I", len(body)) + body)
    return str(path)


# The parts of two drawn things, from back to front: a shape, its middle and half sizes in parts of the width and height,
# and its colour in theirs and in ours.
THINGS = {
    "house": {
        "wall": ("rect", 0.50, 0.55, 0.36, 0.30, (200, 188, 160), (178, 170, 150)),
        "roof": ("rect", 0.50, 0.21, 0.42, 0.05, (120, 50, 40), (96, 48, 44)),
        "chimney": ("rect", 0.72, 0.13, 0.05, 0.04, (150, 80, 60), (120, 74, 62)),
        "round window": ("ellipse", 0.50, 0.33, 0.06, 0.045, (60, 90, 130), (50, 70, 100)),
        "left window": ("rect", 0.27, 0.42, 0.08, 0.06, (60, 90, 130), (50, 70, 100)),
        "right window": ("rect", 0.73, 0.42, 0.08, 0.06, (60, 90, 130), (50, 70, 100)),
        "low left window": ("rect", 0.27, 0.66, 0.08, 0.06, (60, 90, 130), (50, 70, 100)),
        "low right window": ("rect", 0.73, 0.66, 0.08, 0.06, (60, 90, 130), (50, 70, 100)),
        "sign": ("ellipse", 0.50, 0.52, 0.10, 0.04, (210, 170, 60), (180, 150, 70)),
        "door": ("rect", 0.50, 0.73, 0.07, 0.11, (90, 60, 40), (70, 50, 42)),
    },
    "wagon": {
        "box": ("rect", 0.50, 0.45, 0.40, 0.16, (170, 60, 50), (140, 66, 60)),
        "board": ("rect", 0.50, 0.36, 0.34, 0.03, (220, 190, 120), (190, 170, 120)),
        "lamp": ("ellipse", 0.20, 0.48, 0.05, 0.04, (240, 225, 120), (210, 200, 130)),
        "hatch": ("rect", 0.50, 0.50, 0.10, 0.06, (70, 90, 80), (60, 74, 70)),
        "badge": ("ellipse", 0.78, 0.48, 0.06, 0.05, (60, 90, 160), (60, 80, 130)),
        "left wheel": ("ellipse", 0.27, 0.66, 0.12, 0.09, (50, 46, 44), (66, 62, 60)),
        "right wheel": ("ellipse", 0.73, 0.66, 0.12, 0.09, (50, 46, 44), (66, 62, 60)),
        "shaft": ("rect", 0.50, 0.66, 0.08, 0.02, (120, 110, 100), (110, 104, 96)),
    },
}


def place(thing, part, change):
    """The part in pixels, after `change` of it: (move right, move down) in parts of the height, a factor of its width and one
    of its height. "all" is the whole thing, around the middle of the picture."""
    _, cx, cy, rx, ry, *_ = THINGS[thing][part]
    dx, dy, wide, tall = change.get(part, (0, 0, 1, 1))
    x, y, rx, ry = cx * W + dx * H, cy * H + dy * H, rx * W * wide, ry * H * tall
    dx, dy, wide, tall = change.get("all", (0, 0, 1, 1))
    return (x - W / 2) * wide + W / 2 + dx * H, (y - H / 2) * tall + H / 2 + dy * H, rx * wide, ry * tall


def drawn(change, theirs, thing="house"):
    """Theirs before a sky with clouds, lit from the left; ours flat, on plain grey, and in other colours."""
    canvas = Canvas(W, H, (150, 180, 210) if theirs else (128, 128, 128))
    if theirs:
        for x, y, r in [(90, 90, 60), (480, 60, 80), (30, 700, 70), (560, 720, 60)]:
            canvas.ellipse(x, y, r, r / 2, (225, 230, 235))
    for part, (shape, *_, there, here) in THINGS[thing].items():
        cx, cy, rx, ry = place(thing, part, change)
        colour = there if theirs else here
        # An edge around it, a frame inside, and a mark that is not in its middle.
        for by, shade in [(1, 0.55), (0.86, 1), (0.62, 0.75), (0.5, 1.15)]:
            tint = [min(255, int(v * shade)) for v in colour]
            if shape == "rect":
                canvas.rect(cx - rx * by, cy - ry * by, 2 * rx * by, 2 * ry * by, tint)
                if theirs:
                    canvas.rect(cx - rx * by, cy - ry * by, rx * by * 0.4, 2 * ry * by, [min(255, int(v * 1.08)) for v in tint])
            else:
                canvas.ellipse(cx, cy, rx * by, ry * by, tint)
        canvas.ellipse(cx - rx * 0.2, cy + ry * 0.15, min(rx, ry) * 0.2, min(rx, ry) * 0.2, [int(v * 0.4) for v in colour])
    return canvas


def size_of(path):
    return struct.unpack(">II", Path(path).read_bytes()[16:24])


class Case(unittest.TestCase):
    LIMIT = 400  # A comparison runs behind all other work. That it is quick is seen by the work it takes, see `told`.

    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = Path(folder.name)
        self.env = {"PATH": os.environ["PATH"], "HOME": str(self.folder / "home"), "XDG_CACHE_HOME": str(self.folder / "cache"),
                    # Nobody is there, so no test fetches 87 MB. And a loaded computer gets more time than the 23 seconds.
                    "AGENT_TEST_MODELS": "http://127.0.0.1:9", "AGENT_TEST_COMPARE_SECONDS": "200"}
        self.answers = self.folder / "cache/agent-harness/compare/answers"
        self.models = self.folder / "cache/agent-harness/compare-models"
        self.theirs = drawn({}, True).png(self.folder / "theirs.png")

    def ours(self, change=None, name="front", thing="house"):
        return drawn(change or {}, False, thing).png(self.folder / f"{name}.png")

    def run_compare(self, *words):
        return subprocess.run([AGENT, "compare", *words], cwd=self.folder, env=self.env, capture_output=True, text=True, timeout=240)

    def told(self, *words):
        before = self.worked()
        result = self.run_compare(*words)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertLess(self.worked() - before, 45 * max(1, len(words) - 1), "too much work: with nothing else to do 45 seconds of the processor are 12 on the clock")
        self.assertLessEqual(len(result.stdout.splitlines()), 8, result.stdout)
        return result.stdout

    def sheets(self, text):
        return Path(re.search(r"(/\S+)/[^/\s]+\.png", text).group(1))

    def worked(self):
        """The seconds of the processor that all commands of this test took."""
        used = resource.getrusage(resource.RUSAGE_CHILDREN)
        return used.ru_utime + used.ru_stime

    def served(self, body):
        """An address where every file is what `body` writes."""
        class Web(http.server.BaseHTTPRequestHandler):
            def do_GET(self):
                self.send_response(200)
                self.end_headers()
                with contextlib.suppress(OSError):
                    body(self.wfile)

            def log_message(self, *_):
                pass

        server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Web)
        threading.Thread(target=server.serve_forever, daemon=True).start()
        self.addCleanup(server.server_close)
        self.addCleanup(server.shutdown)
        return f"http://127.0.0.1:{server.server_port}"


class Compare(Case):
    def test_what_is_in_place_is_not_said_to_be_off_nor_to_match(self):
        for thing in THINGS:
            theirs = drawn({}, True, thing).png(self.folder / "theirs.png")
            text = self.told(theirs, self.ours(thing=thing))
            self.assertRegex(text, rf"\n{MEASURED}\. Where it is measured, nothing is off")
            self.assertIn("nothing here says that they match", text)

    def test_a_part_that_is_off_is_named_with_its_way_and_how_far(self):
        for thing, part, at in [("house", "door", "50 % across, 7[05] % down"), ("wagon", "badge", "(75|80) % across, (45|50) % down")]:
            theirs = drawn({}, True, thing).png(self.folder / "theirs.png")
            text = self.told(theirs, self.ours({part: (0.02, 0, 1, 1)}, thing=thing))
            self.assertNotIn("all of it", text)
            self.assertRegex(text, rf"OURS IS: {at} [23]\.\d % further right")

    def test_all_of_it_wider_flatter_larger_or_moved_is_said_first(self):
        for change, said in [((0, 0, 1.06, 1), "[567] % wider"), ((0, 0, 1, 0.94), "[567] % flatter"), ((0, 0, 1.05, 1.05), "[456] % larger"),
                             ((0.03, 0, 1, 1), r"[34]\.\d % further right")]:
            text = self.told(self.theirs, self.ours({"all": change}))
            self.assertRegex(text, rf"\n{MEASURED}\. OURS IS, all of it, {said}", str(change))

    def test_another_thing_is_not_measured_and_that_is_said(self):
        text = self.told(self.theirs, self.ours(thing="wagon"))
        self.assertIn("NOT MEASURED, too little is sure", text)
        self.assertNotIn("OURS IS", text)

    def test_the_sheet_is_no_larger_than_a_model_looks_at(self):
        folder = self.sheets(self.told(self.theirs, self.ours({"door": (0.02, 0, 1, 1)})))
        self.assertEqual([p.name for p in folder.glob("*.png")], ["1.png"])
        width, height = size_of(folder / "1.png")
        self.assertLessEqual(width, 1344)
        self.assertLessEqual(height, 1008)

    def test_a_large_pair_is_little_work(self):
        """As they come from a camera and a render. In seconds of the processor, which other work on it does not lengthen."""
        big = [drawn(change, theirs).times(4).png(self.folder / name) for change, theirs, name in [({}, True, "a.png"), ({"door": (0.02, 0, 1, 1)}, False, "b.png")]]
        self.assertRegex(self.told(*big), MEASURED)

    def test_after_its_time_it_stops_and_says_not_measured(self):
        """The real limit, 23 seconds, cannot be set higher than what leaves the sheet its time: the build refuses that."""
        self.env["AGENT_TEST_COMPARE_SECONDS"] = "1"
        before = self.worked()
        result = self.run_compare(self.theirs, self.ours())
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("was not measured within 1 seconds, the computer is too busy", result.stderr)
        self.assertIn("NOT MEASURED, the time ran out", result.stdout)
        self.assertEqual([p.name for p in self.answers.iterdir()], ["lock"])
        self.assertLess(self.worked() - before, 20)

    def test_the_same_two_pictures_are_answered_from_what_is_kept(self):
        ours = self.ours({"door": (0.02, 0, 1, 1)})
        first = self.told(self.theirs, ours)
        kept = [p for p in self.answers.iterdir() if p.name != "lock"]
        self.assertEqual(len(kept), 1)
        os.utime(kept[0], (1, 1))
        # While another one runs, too: nothing is measured.
        with open(self.answers / "lock") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX)
            again = self.told(self.theirs, ours)
        self.assertEqual(again.splitlines()[1:], first.splitlines()[1:])
        self.assertEqual(kept[0].stat().st_mtime, 1)
        # One that was cut off is measured again.
        kept[0].write_text(kept[0].read_text()[:200])
        self.assertEqual(self.told(self.theirs, ours).splitlines()[1:], first.splitlines()[1:])

    def test_one_comparison_at_a_time(self):
        self.answers.mkdir(parents=True)
        with open(self.answers / "lock", "w") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX)
            second = subprocess.Popen([AGENT, "compare", self.theirs, self.ours()], cwd=self.folder, env=self.env, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
            self.assertIn("waiting, for another comparison runs", second.stderr.readline())
        out, _ = second.communicate(timeout=240)
        self.assertEqual(second.returncode, 0)
        self.assertRegex(out, MEASURED)

    def test_the_next_call_says_better_or_worse(self):
        first = self.told(self.theirs, self.ours({"all": (0.03, 0, 1, 1)}))
        self.assertNotIn("Since the last call", first)
        for far, said in [(0.015, "BETTER"), (0.0151, "same"), (0.04, "WORSE")]:
            self.assertIn(f"Since the last call: {said}", self.told(self.theirs, self.ours({"all": (far, 0, 1, 1)})))

    def test_a_webp_is_read_like_the_same_png(self):
        theirs = webp(drawn({}, True), self.folder / "theirs.webp")
        ours = self.ours({"door": (0.02, 0, 1, 1)})
        # Not only read: read right. What is drawn is the same from either file.
        first, second = [self.told(file, ours) for file in (theirs, self.theirs)]
        self.assertEqual(first.splitlines()[1:], second.splitlines()[1:])
        self.assertEqual(*[(self.sheets(text) / "1.png").read_bytes() for text in (first, second)])

    def test_variants_come_nearest_first(self):
        far = self.ours({"all": (0.04, 0, 1, 1)}, name="far")
        near = self.ours({"all": (0.01, 0, 1, 1)}, name="near")
        text = self.told(self.theirs, "--variants", far, near)
        self.assertIn("nearest first", text)
        self.assertEqual(Path(text.splitlines()[0]).name, "variants.png")
        other = self.ours(name="other", thing="wagon")
        self.assertIn("NOT ranked", self.told(self.theirs, "--variants", far, other))

    def test_one_line_for_each_thing_that_cannot_be_compared(self):
        ours = self.ours()
        flat = Canvas(W, H, (10, 10, 10)).png(self.folder / "flat.png")
        other = Canvas(H, W, (10, 10, 10)).png(self.folder / "other.png")
        copy = drawn({}, True)
        copy.rect(0, 0, 3, 3, (0, 0, 0))
        copy = copy.png(self.folder / "copy.png")
        for words, said in [
            ((self.theirs,), "give pairs"),
            ((self.theirs, "gone.png"), "gone.png: No such file"),
            ((self.theirs, self.theirs), "are the same file"),
            ((self.theirs, ours, self.theirs, ours), "are the same file"),
            ((self.theirs, flat), "is empty"),
            ((self.theirs, other), "another aspect ratio"),
            ((self.theirs, copy), "that is not a render"),
            ((self.theirs, "--fast", ours), "unknown option"),
        ]:
            result = self.run_compare(*words)
            self.assertEqual(result.returncode, 2, f"{words}: {result.stdout}")
            self.assertIn(said, result.stderr)
            self.assertEqual(len(result.stderr.splitlines()), 1, result.stderr)

    def test_without_the_detector_things_are_measured_and_a_face_is_said_not_to_be(self):
        text = self.told(self.theirs, self.ours({"door": (0.02, 0, 1, 1)}))
        self.assertRegex(text, MEASURED)
        self.assertRegex(text, rf"\n{NOT_LOOKED}could not be fetched: \S+")
        text = self.told(*FACE)
        self.assertIn(NOT_LOOKED, text)
        self.assertNotIn("the face measured", text)

    def test_a_broken_download_is_not_kept_and_things_are_still_measured(self):
        for body, said in [(lambda out: out.write(bytes(34_000_000)), "is not the file it was"), (lambda out: out.write(b"cut off"), "ended after 7 of 33359088 bytes")]:
            self.env["AGENT_TEST_MODELS"] = self.served(body)
            text = self.told(self.theirs, self.ours({"door": (0.02, 0, 1, 1)}))
            self.assertRegex(text, MEASURED)
            self.assertRegex(text, rf"{NOT_LOOKED}could not be fetched: .*{said}")
            self.assertEqual({p.name for p in self.models.iterdir() if p.suffix != ".part"}, {"lock"})

    def test_a_slow_download_is_not_waited_for(self):
        done = threading.Event()
        self.addCleanup(done.set)
        self.env["AGENT_TEST_MODELS"] = self.served(lambda out: (out.write(bytes(5_000_000)), out.flush(), done.wait(90)))
        text = self.told(self.theirs, self.ours())
        self.assertRegex(text, MEASURED)
        self.assertIn(NOT_LOOKED + "is still being fetched, 5 of 87 MB are there; call it again", text)


def pieces():
    """The detector's files: name to address, size and SHA-256, as the program has them."""
    source = (ROOT / "crates/compare/src/detector.rs").read_text()
    return {name: (address, int(size.replace("_", "")), sha) for name, address, size, sha in
            re.findall(r'name: "(\S+)",\s+address: "(https\S+)",\s+size: ([\d_]+),\s+sha256: "(\w+)"', source)}


@functools.cache
def detector():
    """A folder with the detector: the one of this computer, or one that the tests fetch once."""
    caches = Path(os.environ.get("XDG_CACHE_HOME") or Path.home() / ".cache")
    right = lambda file, size, sha: file.is_file() and file.stat().st_size == size and hashlib.sha256(file.read_bytes()).hexdigest() == sha
    if all(right(caches / "agent-harness/compare-models" / name, size, sha) for name, (_, size, sha) in pieces().items()):
        return caches / "agent-harness/compare-models"
    folder = caches / "agent-harness-build/compare-models"
    folder.mkdir(parents=True, exist_ok=True)
    with open(folder / "lock", "w") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        for name, (address, size, sha) in pieces().items():
            if not right(folder / name, size, sha):
                with urllib.request.urlopen(address, timeout=30) as answer:
                    (folder / name).write_bytes(answer.read())
                if not right(folder / name, size, sha):
                    raise OSError(f"{address} is not the file it was")
    return folder


class Faces(Case):
    """With the detector there."""

    def setUp(self):
        super().setUp()
        try:
            there = detector()
        except OSError as why:
            self.skipTest(f"the face detector cannot be fetched: {why}")
        self.models.mkdir(parents=True)
        for name in pieces():
            (self.models / name).symlink_to(there / name)

    def test_the_lines_of_a_face_are_measured_and_how_far_they_are_off(self):
        text = self.told(*FACE)
        line = text.splitlines()[1]
        self.assertRegex(line, r"^the face measured along these lines only: left eye, right eye, mouth; NOT measured: nose, jaw\. OURS IS: ")
        # They were moved by 3.26 %. The mouth was not.
        for eye in ("left", "right"):
            self.assertRegex(line, rf"{eye} eye 3\.[0-5] % lower")
        self.assertNotIn("mouth", line.split("OURS IS")[1])
        self.assertIn("hair, clothes and outline NOT MEASURED", line)
        self.assertNotIn(NOT_LOOKED, text)
        self.assertEqual([p.name for p in self.sheets(text).glob("*.png")], ["1.png"])
        self.assertEqual(self.told(*FACE).splitlines()[1:], text.splitlines()[1:])

    def test_a_jaw_found_only_in_part_is_said_to_be_and_an_unsure_nose_is_not_measured(self):
        line = self.told(*JAW).splitlines()[1]
        self.assertRegex(line, r"^the face measured along these lines only: left eye, right eye, mouth, jaw \(only in part\); NOT measured: nose\. ")

    def test_a_thing_without_a_face_is_measured_as_without_the_detector(self):
        for thing in THINGS:
            theirs, ours = drawn({}, True, thing).png(self.folder / "theirs.png"), self.ours({"door": (0.02, 0, 1, 1)}, thing=thing)
            text = self.told(theirs, ours).splitlines()
            self.assertEqual(len(text), 2)
            self.assertRegex(text[1], f"^{MEASURED}")
            self.env["XDG_CACHE_HOME"] = str(self.folder / f"without {thing}")
            self.assertEqual(self.told(theirs, ours).splitlines()[1], text[1])
            self.env["XDG_CACHE_HOME"] = str(self.folder / "cache")

    def test_a_face_that_ours_lacks_is_said(self):
        ours = Canvas(640, 640, (128, 128, 128))
        for x, y, half in [(200, 200, 90), (420, 260, 70), (300, 460, 110)]:
            ours.rect(x - half, y - half, 2 * half, 2 * half, (90, 60, 40))
            ours.ellipse(x, y, half * 0.6, half * 0.5, (210, 170, 60))
        text = self.told(FACE[0], ours.png(self.folder / "ours.png"))
        self.assertIn("Theirs shows a face and ours none in that place: THE FACE IS NOT MEASURED", text)

    def test_a_face_that_there_was_no_time_for_is_not_measured(self):
        self.env["AGENT_TEST_COMPARE_SECONDS"] = "1"
        result = self.run_compare(*FACE)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("was not measured within 1 seconds", result.stderr)
        self.assertIn("NOT MEASURED", result.stdout)
        self.assertNotIn("the face measured", result.stdout)
        self.assertEqual([p.name for p in self.answers.iterdir()], ["lock"])

    def test_what_older_versions_fetched_goes_and_a_broken_file_is_fetched_anew(self):
        """And the other file, which is whole, is not fetched again."""
        name = "glr_head_small.tflite"
        whole = (self.models / name).read_bytes()
        (self.models / name).unlink()
        (self.models / name).write_bytes(whole[:-1] + b"?")
        (self.models / "runtime").mkdir()
        (self.models / "runtime/weights.bin").write_text("large")
        (self.models / "worker.py").write_text("old")
        self.env["AGENT_TEST_MODELS"] = self.served(lambda out: out.write(whole))
        self.assertIn("the face measured", self.told(*FACE))
        self.assertEqual({p.name for p in self.models.iterdir()}, {*pieces(), "lock"})
        self.assertEqual((self.models / name).read_bytes(), whole)


if __name__ == "__main__":
    unittest.main()
