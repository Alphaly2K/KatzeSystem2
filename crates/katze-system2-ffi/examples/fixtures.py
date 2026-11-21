#!/usr/bin/env python3
"""Generate original synthetic resources for the C host smoke test."""
from pathlib import Path
import struct
import sys
import zlib


def words(*values):
    return struct.pack(f"<{len(values)}I", *values)


def instruction(opcode, *operands):
    return bytes([opcode]) + b"".join(bytes([3]) + words(value) for value in operands)


def native(index, *args):
    return b"".join(instruction(0x25, arg) for arg in args) + instruction(0x2B, index, 4 * len(args))


def with_handle(index, handle_address, *args):
    return (b"".join(instruction(0x25, arg) for arg in args)
            + b"\x25\x13" + words(handle_address)
            + instruction(0x2B, index, 4 * (len(args) + 1)))


def float_bits(value):
    return struct.unpack("<I", struct.pack("<f", value))[0]


root = Path(sys.argv[1])
root.mkdir(parents=True, exist_ok=True)
code = b"".join([
    native(66, 2, 0, 64),  # Create a plane under the root, at task ID 4.
    instruction(0x26, 0),
    native(79, 4, float_bits(16.0), float_bits(12.0), 0xFF2070C0),
    native(92, 4, 1),
    native(113),  # Read the host's offscreen output back into a script image.
    instruction(0x26, 4),
    native(935, 5, 0, 80, 1, 0),
    instruction(0x26, 8),
    native(161, 5, 100),
    native(157, 5, 1),
    native(567, 96, 112),
    native(29, 128, 144),
    instruction(0x26, 12),
    native(29, 128, 144),
    instruction(0x26, 16),
    with_handle(31, 12, 160, 1, 4),
    instruction(0x26, 20),
    with_handle(31, 16, 176, 1, 4),
    instruction(0x26, 24),
    with_handle(31, 12, 192, 1, 4),
    instruction(0x26, 28),
    with_handle(32, 12),
    instruction(0x3B),
])
strings = [(64, b"plane"), (80, b"tone.ogg"), (96, b"probe.log"),
           (112, b"host write"), (128, b"transfer.bin"), (144, b"wr"),
           (160, b"BASE"), (176, b"XXXX"), (192, b"tail")]
def kcs(code, strings):
    pointers = bytearray()
    text = bytearray()
    for address, value in strings:
        pointers.extend(words(len(strings) * 8 + len(text), address))
        text.extend(value + b"\0")
    init = pointers + text
    a, b = len(code), len(init)
    header = b"KCS\0" + words(2, 0, 52, a, 52 + a, len(strings), b, 256, 128, 52 + a + b, 0, a + b)
    return header + zlib.compress(code + init)


(root / "main.kcs").write_bytes(kcs(code, strings))
movie = b"".join([
    native(265, 64),
    instruction(0x26, 0),
    b"\x25\x13" + words(0) + instruction(0x25, 2) + instruction(0x2B, 266, 8),
    instruction(0x26, 4),
    instruction(0x3B),
])
(root / "movie.kcs").write_bytes(kcs(movie, [(64, b"sample.movie")]))
(root / "sample.movie").write_bytes(b"synthetic movie resource")

particle = b"".join([
    native(66, 16, 0, 64),
    instruction(0x26, 0),
    native(693, 4, 80, 112, 1, 0, 128),
    instruction(0x26, 4),
    native(272, 4),
    native(273, 4),
    native(272, 4),
    instruction(0x3B),
])
(root / "particle.kcs").write_bytes(kcs(particle, [(64, b"effect"), (80, b"fx.eff")]))
(root / "fx.eff").write_bytes(b"synthetic host effect")
