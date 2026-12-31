"""Small screens drawn here, for test_layout.py: python3 draw_screen.py OUT.png [NAME=PX ...]"""

import struct
import sys
import zlib

W, H = 640, 480
PAGE, BAR, CARD, INK = (30, 30, 34), (44, 44, 50), (48, 50, 62), (220, 220, 220)


class Screen:
    def __init__(self, w=W, h=H, ground=PAGE):
        self.w, self.h = w, h
        self.rows = [bytearray(ground * w) for _ in range(h)]

    def fill(self, x, y, w, h, color):
        for row in self.rows[max(y, 0) : y + h]:
            row[max(x, 0) * 3 : min(x + w, self.w) * 3] = bytes(color) * max(min(x + w, self.w) - max(x, 0), 0)

    def words(self, x, y, letters, color=INK):
        """Words of letters 5 px wide and 9 high, hollow so that they are no boxes. Returns where the last one ends."""
        for number, long in enumerate(letters):
            for _ in range(long):
                self.fill(x, y, 1, 9, color)
                self.fill(x, y, 5, 1, color)
                self.fill(x, y + 4, 4, 1, color)
                x += 7
            x += 4 if number + 1 < len(letters) else -2
        return x

    def png(self):
        def part(kind, data):
            return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

        data = zlib.compress(b"".join(b"\0" + bytes(row) for row in self.rows), 1)
        return b"\x89PNG\r\n\x1a\n" + part(b"IHDR", struct.pack(">IIBBBBB", self.w, self.h, 8, 2, 0, 0, 0)) + part(b"IDAT", data) + part(b"IEND", b"")


def page(header=0, gap=0, card=0):
    """A bar with a name and a field, a column with a title and three panels under it, and three cards side by side."""
    screen = Screen()
    screen.fill(0, 0, W, 40, BAR)
    screen.words(80 + header, 16, [5])
    screen.words(160 + header, 16, [4])
    screen.fill(430 + header, 9, 130, 22, CARD)
    screen.words(440 + header, 16, [6])
    screen.words(80, 60, [7, 5])
    y = 84
    for number in range(3):
        y += gap if number == 2 else 0
        screen.fill(80, y, 480, 64, CARD)
        screen.words(96, y + 16, [5, 3, 6])
        screen.words(96, y + 39, [8, 4])
        y += 76
    for number in range(3):
        x, top = 80 + number * 165, 330 + (card if number == 1 else 0)
        screen.fill(x, top, 150, 90, CARD)
        screen.words(x + 16, top + 16, [5])
        screen.words(x + 16, top + 65, [7])
    return screen.png()


if __name__ == "__main__":
    out, named = sys.argv[1], dict(arg.split("=") for arg in sys.argv[2:])
    with open(out, "wb") as file:
        file.write(page(**{name: int(value) for name, value in named.items()}))
