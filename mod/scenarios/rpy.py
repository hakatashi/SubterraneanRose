#!/usr/bin/env python3
"""Read the replays of th11, and compare one that the recorder has saved with one that the game has saved.

Usage: rpy.py <saved by the recorder> <saved by the game>
"""

import struct
import sys

HEADER, BODY_HEADER, STAGE_HEADER = 0x24, 0x70, 0x90
SPELL_TIMES = slice(0x3C, 0x8C)  # In the header of a stage. What the clock said, so it differs every time.
INPUT = 6
END_OF_INPUT = b"\xff" * INPUT
# After the end of a stage, the game keeps recording until the next one is loaded. After the last one, it does so for
# about 120 frames while the menu is open.
MAX_TAIL = 180


def decrypt(data, key, step, block):
    out = bytearray(data)
    left = len(data)
    if left % block < block // 4:
        left -= left % block
    left -= len(data) & 1
    at = start = 0
    while left > 0:
        block = min(block, left)
        for skip in (1, 2):
            for back in range(skip, block + 1, 2):
                out[start + block - back] = data[at] ^ key
                at += 1
                key = (key + step) & 0xFF
        start += block
        left -= block
    return bytes(out)


def decompress(data):
    total = len(data) * 8
    at = 0
    out = bytearray()

    def take(n):
        nonlocal at
        first = at // 8
        part = int.from_bytes(data[first : first + 4].ljust(4, b"\0"), "big")
        value = part >> (32 - at % 8 - n) & ((1 << n) - 1)
        at += n
        return value

    while at < total:
        if take(1):
            out.append(take(8))
            continue
        position = take(13)
        if not position:
            return bytes(out)
        length = take(4) + 3
        distance = (len(out) + 1 - position) % 0x2000
        if not 0 < distance <= len(out):
            raise ValueError("the compressed data is damaged")
        for _ in range(length):
            out.append(out[-distance])
    raise ValueError("the compressed data has no end")


def read(file):
    """Return the header of the body, and {stage: (header, inputs, frame rates)}. Raises ValueError if it is damaged."""
    if file[:4] != b"t11r" or len(file) < HEADER:
        raise ValueError("not a replay of th11")
    text, packed, size = struct.unpack_from("<I", file, 0xC) + struct.unpack_from("<II", file, 0x1C)
    if text != HEADER + packed or file[text : text + 4] != b"USER":
        raise ValueError("wrong size")
    body = decompress(decrypt(decrypt(file[HEADER:text], 0xAA, 0xE1, 0x800), 0x3D, 0x7A, 0x40))
    if len(body) != size:
        raise ValueError(f"{len(body)} bytes instead of {size}")
    stages, at = {}, BODY_HEADER
    for _ in range(struct.unpack_from("<i", body, 0x58)[0]):
        head = body[at : at + STAGE_HEADER]
        number, count, length = struct.unpack_from("<H2xii", head)
        data = body[at + STAGE_HEADER : at + STAGE_HEADER + length]
        if len(data) != length or count * INPUT > length:
            raise ValueError(f"stage {number} is cut off")
        stages[number] = (head, data[: count * INPUT], data[count * INPUT :])
        at += STAGE_HEADER + length
    if at != size:
        raise ValueError("bytes after the last stage")
    return body[:BODY_HEADER], stages


def same_play(file, other):
    """Tell if two files are from the same play, done twice. What depends on the clock may differ: the times of the
    spells, and how long a stage goes on after its end, until the next one is loaded."""
    (_, a), (_, b) = read(file), read(other)
    if a.keys() != b.keys():
        return False
    for number, (head, inputs, _) in a.items():
        head_other, inputs_other, _ = b[number]
        for part in (slice(0, 4), slice(12, SPELL_TIMES.start), slice(SPELL_TIMES.stop, STAGE_HEADER)):
            if head[part] != head_other[part]:
                return False
        short, long = sorted((inputs, inputs_other), key=len)
        if not long.startswith(short) or len(long) - len(short) > MAX_TAIL * INPUT:
            return False
    return True


def info(file):
    """Return the lines of text that the game shows for the file."""
    at = struct.unpack_from("<I", file, 0xC)[0]
    size = struct.unpack_from("<I", file, at + 4)[0]
    return file[at + 12 : at + size].rstrip(b"\0").decode("cp932").split("\r\n")


def name(file):
    return read(file)[0][:8].decode("ascii").rstrip()


def differences(ours, game):
    """Compare a file of the recorder with one of the game for the same run. The name and the time may differ."""
    found = []
    (head_a, a), (head_b, b) = read(ours), read(game)
    for field, start, end in (("flags", 8, 0xC), ("settings", 0x18, 0x54), ("stages, shot and end", 0x58, 0x70)):
        if head_a[start:end] != head_b[start:end]:
            found.append(f"{field}: {head_a[start:end].hex()} / {head_b[start:end].hex()}")
    if head_a[0x14:0x18] != head_b[0x14:0x18]:
        found.append("the score")
    slow_a, slow_b = (struct.unpack_from("<f", h, 0x54)[0] for h in (head_a, head_b))
    if abs(slow_a - slow_b) > 0.5:
        found.append(f"slow rate: {slow_a} / {slow_b}")
    if a.keys() != b.keys():
        return [*found, f"stages: {list(a)} / {list(b)}"]
    for number, (head, inputs, rates) in a.items():
        head_game, inputs_game, rates_game = b[number]
        if head[:4] + head[12:] != head_game[:4] + head_game[12:]:
            found.append(f"header of stage {number}")
        tail = len(inputs_game) - len(inputs)
        last = number == max(a)
        if not inputs_game.startswith(inputs) or not 0 <= tail <= (MAX_TAIL * INPUT if last else 0):
            found.append(f"input of stage {number}: {len(inputs) // INPUT} / {len(inputs_game) // INPUT} frames")
        if not rates_game.startswith(rates):
            found.append(f"frame rates of stage {number}")

    def lines(file):
        return [line for line in info(file) if not line.startswith(("Name ", "Date ", "Slow Rate "))]

    if lines(ours) != lines(game):
        found.append(f"text: {lines(ours)} / {lines(game)}")
    return found


def main():
    files = []
    for path in sys.argv[1:3]:
        with open(path, "rb") as f:
            files.append(f.read())
    found = differences(*files)
    print("\n".join(found) or "equal")
    return 1 if found else 0


if __name__ == "__main__":
    sys.exit(main())
