"""`agent layout`: faults in alignment and spacing are measured on screens that are drawn here, and what has no rows and
columns is let be. Then the same beneath `proof`, at `done` and for the judge."""

import json
import random
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

from draw_screen import Screen, page
from task_case import AGENT, TaskCase

DRAW = Path(__file__).resolve().parent / "draw_screen.py"


class Measured(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.folder = Path(self.tmp.name)

    def layout(self, *pictures, args=(), code=0):
        names = []
        for number, data in enumerate(pictures):
            file = self.folder / f"screen{number}.png"
            file.write_bytes(data)
            names.append(str(file))
        run = subprocess.run([AGENT, "layout", *names, *args, "--out", str(self.folder / "out")], capture_output=True, text=True)
        self.assertEqual(run.returncode, code, run.stdout + run.stderr)
        return run.stdout + run.stderr

    def faults(self, said):
        return [line for line in said.splitlines() if line[:1].isdigit()]

    def test_what_is_right_is_not_spoken_of(self):
        self.assertEqual(self.layout(page()).strip(), "layout: nothing off")

    def test_a_header_off_the_content_is_named_with_both_ends(self):
        for shift in (8, 24, 74):
            said = self.layout(page(header=shift))
            self.assertIn(f"header's left edge (text at {80 + shift},16) is at x={80 + shift}, the content begins at x=80: move it {shift} px left", said)
            self.assertIn(f"header's right edge (field at {430 + shift},9) is at x={560 + shift}, the content ends at x=560: move it {shift} px left", said)
        marked = Path(said.split("Marked: ")[1].strip())
        self.assertEqual(marked.read_bytes()[:8], b"\x89PNG\r\n\x1a\n")

    def test_one_gap_unlike_the_others(self):
        said = self.faults(self.layout(page(gap=6)))
        self.assertTrue(any("gap before the" in line and "is 18 px, the others in its stack 12" in line for line in said), said)

    def test_one_of_a_row_sticks_out(self):
        said = self.faults(self.layout(page(card=3)))
        self.assertTrue(any("panel at 245,333: its top is 3 px off its row: begin it at y=330" in line for line in said), said)

    def test_a_photo_and_a_view_in_space_are_let_be(self):
        random.seed(1)
        noise = Screen(400, 300)
        noise.rows = [bytearray(random.randbytes(400 * 3)) for _ in range(300)]
        # A sky, a ground and a few things at odd places.
        view = Screen(ground=(110, 160, 220))
        view.fill(0, 300, 640, 180, (90, 120, 60))
        for x, y, size in ((60, 250, 70), (233, 281, 41), (401, 190, 130), (577, 322, 33)):
            for row in range(size):
                view.fill(x - row // 2, y + row, row + 1, 1, (120 + size, 80, 60))
        for picture in (noise, view):
            self.assertEqual(self.layout(picture.png()).strip(), "layout: nothing off")

    def test_eight_lines_at_most_for_all_pictures_and_each_named(self):
        said = self.faults(self.layout(*[page(header=30, gap=6, card=3)] * 4))
        self.assertEqual(len(said), 8, said)
        self.assertTrue(said[0].startswith("1 screen0.png: header's left edge"), said)

    def test_blocks_a_page_said_itself(self):
        blocks = [{"x": 110, "y": 10, "w": 60, "h": 10, "kind": "text"}, {"x": 500, "y": 8, "w": 80, "h": 20, "kind": "box"}]
        blocks += [{"x": 80, "y": 60 + 40 * row, "w": 500, "h": 30, "kind": "box"} for row in range(4)]
        blocks += [{"x": 90, "y": 70 + 40 * row, "w": 90, "h": 10, "kind": "text"} for row in range(4)]
        blocks.append({"x": 0, "y": 36, "w": 640, "h": 1, "kind": "rule"})
        (self.folder / "boxes.json").write_text(json.dumps(blocks))
        said = self.layout(page(), args=("--boxes", str(self.folder / "boxes.json")))
        self.assertIn("is at x=110, the content begins at x=80: move it 30 px left", said)
        script = subprocess.run([AGENT, "layout", "--script"], capture_output=True, text=True, check=True).stdout
        self.assertIn("JSON.stringify", script)

    def test_what_is_no_picture(self):
        self.assertIn("screen0.png:", self.layout(b"not one", code=1))
        self.assertIn("agent layout PICTURE", self.layout(code=2))


class Screens(TaskCase):
    def draw(self, kind, *drawn):
        self.task("add", "A page of prices", "--as", kind)
        slot = self.begin()
        self.write("a.txt", "drawn\n", slot)
        # Nothing to draw before the work, or the picture after would be the one before.
        proof = f"! grep -q drawn a.txt || {sys.executable} -B {DRAW} shot.png {' '.join(drawn)}; echo shot.png"
        return slot, self.task("proof", "1", proof, cwd=slot, who="w1")

    def test_a_screen_is_measured_refused_once_and_the_judge_sees_what_stayed(self):
        slot, said = self.draw("screen", "header=24")
        self.assertIn("Alignment and spacing, measured on your pictures; repair these:\n  1 header's left edge", said)
        self.assertIn("Marked: ", said)
        said = self.task("done", "1", "Drew it", cwd=slot, who="w1", code=1)
        self.assertIn("Alignment and spacing are off, measured on your pictures:", said)
        self.assertIn("header's right edge", said)
        self.assertIn("Run the same `done` again", said)
        self.task("done", "1", "Drew it", cwd=slot, who="w1")
        said = self.task("judge", who="j")
        self.assertIn("Measured, the worker left these:", said)
        self.assertIn("header's left edge", said)
        self.assertIn("Marked: ", said)

    def test_a_screen_that_was_repaired_passes_at_once(self):
        slot, said = self.draw("screen")
        self.assertNotIn("Alignment and spacing", said)
        self.task("done", "1", "Drew it", cwd=slot, who="w1")
        self.assertNotIn("Measured", self.task("judge", who="j"))

    def test_other_kinds_of_work_are_not_measured(self):
        slot, said = self.draw("fix", "header=24")
        self.assertNotIn("Alignment and spacing", said)
        self.task("done", "1", "Fixed it", cwd=slot, who="w1")


if __name__ == "__main__":
    unittest.main()
