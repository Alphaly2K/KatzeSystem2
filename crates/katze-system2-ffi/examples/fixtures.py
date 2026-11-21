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
    instruction(0x3B),
])
init = words(32, 64, 38, 80, 47, 96, 57, 112) + b"plane\0tone.ogg\0probe.log\0host write\0"
a, b = len(code), len(init)
header = b"KCS\0" + words(2, 0, 52, a, 52 + a, 4, b, 128, 128, 52 + a + b, 0, a + b)
(root / "main.kcs").write_bytes(header + zlib.compress(code + init))
