"""`agent compare`: drawn things, made-up point pairs with planted changes and wrong pairs, and what the command says."""

import math
import os
import random
import re
import struct
import subprocess
import tempfile
import unittest
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
AGENT = str(ROOT / "bin/agent")
W, H = 600, 800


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

    def nearer(self, by, right):
        """The same seen from nearer: larger around the middle, and moved right by some pixels."""
        other = Canvas(self.w, self.h, (0, 0, 0))
        across = [min(self.w - 1, max(0, int((x - right - self.w / 2) / by + self.w / 2))) for x in range(self.w)]
        for y in range(self.h):
            row = self.rows[min(self.h - 1, max(0, int((y - self.h / 2) / by + self.h / 2)))]
            other.rows[y] = bytearray(b"".join(row[3 * x:3 * x + 3] for x in across))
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


# The parts of three drawn things, from back to front: a shape, its middle and half sizes in parts of the width and
# height, and its colour in theirs and in ours.
THINGS = {
    "head": {
        "hair": ("ellipse", 0.50, 0.42, 0.33, 0.32, (30, 26, 28), (12, 12, 16)),
        "face": ("ellipse", 0.50, 0.475, 0.27, 0.27, (205, 160, 140), (188, 150, 128)),
        "left eye": ("ellipse", 0.39, 0.40, 0.065, 0.028, (235, 232, 230), (215, 215, 220)),
        "right eye": ("ellipse", 0.61, 0.40, 0.065, 0.028, (235, 232, 230), (215, 215, 220)),
        "mouth": ("ellipse", 0.50, 0.60, 0.09, 0.025, (170, 80, 85), (150, 90, 90)),
        "nose": ("ellipse", 0.50, 0.49, 0.035, 0.050, (188, 138, 120), (170, 130, 112)),
    },
    "house": {
        "wall": ("rect", 0.50, 0.55, 0.36, 0.30, (200, 188, 160), (178, 170, 150)),
        "roof": ("rect", 0.50, 0.21, 0.42, 0.05, (120, 50, 40), (96, 48, 44)),
        "left window": ("rect", 0.30, 0.42, 0.08, 0.06, (60, 90, 130), (50, 70, 100)),
        "right window": ("rect", 0.70, 0.42, 0.08, 0.06, (60, 90, 130), (50, 70, 100)),
        "door": ("rect", 0.50, 0.73, 0.07, 0.11, (90, 60, 40), (70, 50, 42)),
    },
    "chair": {
        "back": ("rect", 0.50, 0.28, 0.24, 0.18, (150, 95, 50), (130, 90, 60)),
        "hole": ("ellipse", 0.50, 0.26, 0.10, 0.06, (240, 225, 200), (40, 34, 30)),
        "seat": ("rect", 0.50, 0.53, 0.30, 0.04, (180, 60, 60), (140, 60, 64)),
        "left leg": ("rect", 0.24, 0.74, 0.025, 0.17, (110, 70, 40), (96, 66, 48)),
        "right leg": ("rect", 0.76, 0.74, 0.025, 0.17, (110, 70, 40), (96, 66, 48)),
    },
}


def place(thing, part, change):
    """The part in pixels, after `change` of it: (move right, move down) in parts of the height, and a factor of size, or
    one of its width and one of its height."""
    _, cx, cy, rx, ry, *_ = THINGS[thing][part]
    dx, dy, wide, *tall = change.get(part, (0, 0, 1))
    return cx * W + dx * H, cy * H + dy * H, rx * W * wide, ry * H * (tall[0] if tall else wide)


def drawn(change, theirs, thing="head"):
    """Theirs before a busy background, with a shadow; ours flat, and in other colours."""
    canvas = Canvas(W, H, (38, 52, 74) if theirs else (128, 128, 128))
    if theirs:
        dice = random.Random(3)
        for _ in range(140):
            canvas.rect(dice.randrange(-40, W), dice.randrange(-40, H), dice.randrange(10, 130), dice.randrange(10, 130), [dice.randrange(256) for _ in range(3)])
        canvas.ellipse(0.62 * W, 0.52 * H, 0.33 * W, 0.34 * H, (25, 20, 22))
    for part, (shape, *_, there, here) in THINGS[thing].items():
        cx, cy, rx, ry = place(thing, part, change)
        colour = there if theirs else here
        if shape == "rect":
            canvas.rect(cx - rx, cy - ry, 2 * rx, 2 * ry, colour)
        else:
            canvas.ellipse(cx, cy, rx, ry, colour)
    return canvas


def points(change, wrong=0.0, noise=0.7, seed=1, keep=lambda x, y: True, thing="head"):
    """Lines of point pairs on the outlines and insides of the parts: the truth, a little noise, and wrong pairs."""
    dice = random.Random(seed)
    lines = []
    for part, (shape, _, _, wide, tall, *_) in THINGS[thing].items():
        count = 40 if wide * tall > 0.03 else 16
        cx, cy, rx, ry = place(thing, part, {})
        ox, oy, orx, ory = place(thing, part, change)
        spots = [(math.cos(2 * math.pi * n / count), math.sin(2 * math.pi * n / count)) for n in range(count)]
        if shape == "rect":
            spots = [(a / max(abs(a), abs(b)), b / max(abs(a), abs(b))) for a, b in spots]
        spots += [(0.5 * a, 0.5 * b) for a, b in spots[::2]]
        for a, b in spots:
            theirs = (cx + a * rx, cy + b * ry)
            if not keep(theirs[0] / W, theirs[1] / H):
                continue
            ours = (ox + a * orx + dice.gauss(0, noise), oy + b * ory + dice.gauss(0, noise))
            sure = round(dice.uniform(0.6, 1.0), 2)
            if dice.random() < wrong:
                ours = (min(W - 1, max(0, theirs[0] + dice.uniform(-90, 90))), min(H - 1, max(0, theirs[1] + dice.uniform(-90, 90))))
            lines.append(f"{ours[0]:.2f} {ours[1]:.2f} {theirs[0]:.2f} {theirs[1]:.2f} {sure}")
    return "\n".join(lines) + "\n"


def size_of(path):
    return struct.unpack(">II", Path(path).read_bytes()[16:24])


class Compare(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = Path(folder.name)
        self.env = {"PATH": os.environ["PATH"], "HOME": str(self.folder / "home"), "XDG_CACHE_HOME": str(self.folder / "cache")}
        self.theirs = drawn({}, True).png(self.folder / "theirs.png")

    def ours(self, change=None, name="front", pairs=True, thing="head", said=None, **how):
        """Ours with `change`, and points that say so, or that say `said`."""
        path = drawn(change or {}, False, thing).png(self.folder / f"{name}.png")
        if pairs:
            (self.folder / f"{name}.points.txt").write_text(points((change or {}) if said is None else said, thing=thing, **how))
        return path

    def run_compare(self, *words):
        return subprocess.run([AGENT, "compare", *words], cwd=self.folder, env=self.env, capture_output=True, text=True)

    def told(self, *words):
        result = self.run_compare(*words)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertLessEqual(len(result.stdout.splitlines()), 8, result.stdout)
        return result.stdout

    def places(self, text):
        return re.findall(r"^\d: (.*)$", text, re.M)

    def sheets(self, text):
        return Path(re.search(r"(/\S+)/[^/\s]+\.png", text).group(1))

    def test_no_move_no_place_whatever_is_wrong(self):
        for wrong in (0.0, 0.1, 0.3):
            for seed in range(4):
                text = self.told(self.theirs, self.ours(wrong=wrong, seed=seed))
                self.assertEqual(self.places(text), [], f"wrong {wrong} seed {seed}: {text}")
                self.assertNotIn("CAMERA", text)
                self.assertIn("NOT a pass", text)

    def test_a_planted_move_is_the_one_place(self):
        for thing, part in [("head", "mouth"), ("house", "door"), ("chair", "hole")]:
            theirs = drawn({}, True, thing).png(self.folder / "theirs.png")
            for wrong in (0.0, 0.1, 0.3):
                text = self.told(theirs, self.ours({part: (0, 0.02, 1)}, thing=thing, wrong=wrong))
                places = self.places(text)
                self.assertEqual(len(places), 1, text)
                self.assertRegex(places[0], r"^(1\.[7-9]|2\.[0-3]) % lower$")
                self.assertNotIn("CAMERA", text)

    def test_two_changes_come_largest_first(self):
        text = self.told(self.theirs, self.ours({"mouth": (0.03, 0, 1), "left eye": (0, 0, 1.3)}, wrong=0.1))
        self.assertRegex(text, r"\n1: (2\.[7-9]|3\.[0-3]) % further right\n2: (2[6-9]|3[0-4]) % larger\n")

    def test_what_changed_is_said_by_the_simplest_word_and_its_size(self):
        """Its two sides move against each other: together they are no move at all."""
        for change, said in [((0, 0, 0.75, 1), r"^2[2-8] % narrower$"), ((0, 0, 1.25, 1), r"^2[2-8] % wider$"),
                             ((0, 0, 1, 1.4), r"^(3[6-9]|4[0-4]) % taller$"), ((0, 0, 1.3), r"^(2[7-9]|3[0-3]) % larger$")]:
            for thing, part in [("head", "mouth"), ("house", "left window"), ("chair", "hole")]:
                theirs = drawn({}, True, thing).png(self.folder / "theirs.png")
                text = self.told(theirs, self.ours({part: change}, thing=thing, wrong=0.1))
                places = self.places(text)
                self.assertEqual(len(places), 1, f"{part} {change}: {text}")
                self.assertRegex(places[0], said, part)

    def test_where_one_edge_stays_only_the_other_is_named(self):
        theirs = drawn({}, True, "house").png(self.folder / "theirs.png")
        text = self.told(theirs, self.ours({"door": (0, 0.0275, 1, 0.75)}, thing="house", wrong=0.1))
        self.assertRegex(text, r"\n1: top edge (5\.[0-9]|6\.0) % lower\n")

    def test_a_width_the_pictures_do_not_show_is_unsure(self):
        text = self.told(self.theirs, self.ours(said={"mouth": (0, 0, 0.7, 1), "left eye": (0, 0, 1, 1.8)}, wrong=0.1))
        self.assertEqual(self.places(text), [], text)
        self.assertRegex(text, r"unsure: .*50 % across, 60 % down")

    def from_nearer(self):
        """The point pairs of a render that is 4 % larger and 2 % of the width too far right."""
        moved = []
        for line in points({}, wrong=0.1).splitlines():
            ox, oy, tx, ty, sure = line.split()
            moved.append(f"{(float(ox) - 300) * 1.04 + 312} {(float(oy) - 400) * 1.04 + 400} {tx} {ty} {sure}")
        (self.folder / "front.points.txt").write_text("\n".join(moved))

    def test_a_moved_camera_is_said_first_and_not_as_places(self):
        ours = drawn({}, False).nearer(1.04, 12).png(self.folder / "front.png")
        self.from_nearer()
        text = self.told(self.theirs, ours)
        self.assertRegex(text, r"CAMERA FIRST: ours sits 1\.[3-7] % right and is 4 % too large")
        self.assertEqual(self.places(text), [], text)

    def test_a_camera_error_the_pictures_do_not_show_is_unsure(self):
        ours = self.ours(pairs=False)
        self.from_nearer()
        text = self.told(self.theirs, ours)
        self.assertNotIn("CAMERA FIRST", text)
        self.assertEqual(self.places(text), [], text)
        self.assertRegex(text, r"unsure: the whole picture")

    def test_a_part_whose_points_are_all_wrong_together_is_unsure_and_no_place(self):
        for part, change in [("mouth", (0, 0.02, 1)), ("left eye", (0.02, 0, 1)), ("nose", (0.015, -0.015, 1)), ("right eye", (0, 0, 1.3))]:
            text = self.told(self.theirs, self.ours(said={part: change}, wrong=0.1))
            self.assertEqual(self.places(text), [], text)
            self.assertIn("unsure: ", text)

    def test_beside_points_that_are_wrong_together_a_true_move_is_still_found(self):
        text = self.told(self.theirs, self.ours({"mouth": (0, 0.02, 1)}, said={"mouth": (0, 0.02, 1), "left eye": (0.03, 0, 1)}, wrong=0.1))
        self.assertEqual(len(self.places(text)), 1, text)
        self.assertRegex(self.places(text)[0], "% lower$")
        self.assertRegex(text, r"unsure: 40 % across, 40 % down")

    def test_what_has_no_points_is_not_measured_and_marks_nothing(self):
        text = self.told(self.theirs, self.ours({"right eye": (0, 0.03, 1)}, keep=lambda x, y: x < 0.5))
        self.assertEqual(self.places(text), [], text)
        self.assertRegex(text, r"look yourself: not measured: .*\bright\b")

    def test_unsure_and_lone_points_make_no_place(self):
        ours = self.ours()
        lines = (self.folder / "front.points.txt").read_text().splitlines()
        lines += [f"300 {100 + n * 3} 300 {60 + n * 3} 0.4" for n in range(12)]
        lines += ["300 790 300 720 0.99"]
        (self.folder / "front.points.txt").write_text("\n".join(lines))
        self.assertEqual(self.places(self.told(self.theirs, ours)), [])

    def test_the_sheets_are_no_larger_than_a_model_looks_at(self):
        text = self.told(self.theirs, self.ours({"mouth": (0, 0.02, 1)}))
        folder = self.sheets(text)
        self.assertEqual(sorted(p.name for p in folder.glob("*.png")), ["1-beside.png", "1-overlay.png", "1-points.png", "look.png"])
        for sheet in folder.glob("*.png"):
            width, height = size_of(sheet)
            self.assertLessEqual(width, 1344, sheet.name)
            self.assertLessEqual(height, 896, sheet.name)

    def test_without_point_pairs_nothing_is_measured_and_that_is_said(self):
        text = self.told(self.theirs, self.ours(pairs=False))
        self.assertIn("NOT MEASURED", text)
        self.assertEqual(sorted(p.name for p in self.sheets(text).glob("*.png")), ["1-beside.png", "1-overlay.png"])

    def test_the_next_call_says_better_or_worse(self):
        first = self.told(self.theirs, self.ours({"mouth": (0, 0.03, 1)}))
        self.assertNotIn("Since the last call", first)
        self.assertIn("Since the last call: BETTER", self.told(self.theirs, self.ours({"mouth": (0, 0.012, 1)}, seed=5)))
        self.assertIn("Since the last call: same", self.told(self.theirs, self.ours({"mouth": (0, 0.012, 1)}, seed=6)))
        self.assertIn("Since the last call: WORSE", self.told(self.theirs, self.ours({"mouth": (0, 0.04, 1)}, seed=7)))

    def test_a_webp_is_read_like_the_same_png(self):
        theirs = webp(drawn({}, True), self.folder / "theirs.webp")
        ours = self.ours({"mouth": (0, 0.02, 1)})
        self.assertEqual(self.places(self.told(theirs, ours)), self.places(self.told(self.theirs, ours)))
        # Not only read: read right. Ours laid on theirs is the same picture from either file.
        first = (self.sheets(self.told(theirs, ours)) / "1-overlay.png").read_bytes()
        self.assertEqual(first, (self.sheets(self.told(self.theirs, ours)) / "1-overlay.png").read_bytes())

    def test_variants_come_nearest_first(self):
        far = self.ours({"mouth": (0, 0.05, 1), "left eye": (0.02, 0, 1)}, name="far")
        near = self.ours({"mouth": (0, 0.01, 1)}, name="near")
        text = self.told(self.theirs, "--variants", far, near)
        self.assertIn("nearest first", text)
        self.assertEqual(Path(text.splitlines()[0]).name, "variants.png")
        unmeasured = self.ours(name="bare", pairs=False)
        self.assertIn("NOT ranked", self.told(self.theirs, "--variants", far, unmeasured))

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
        for pairs, said in [("1 2 3 4\n", "line 1: want")]:
            (self.folder / "front.points.txt").write_text(pairs)
            self.assertIn(said, self.run_compare(self.theirs, ours).stderr)


if __name__ == "__main__":
    unittest.main()
