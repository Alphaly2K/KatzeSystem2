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


def push_local(address):
    return b"\x25\x13" + words(address)


def with_handle(index, handle_address, *args):
    return (b"".join(instruction(0x25, arg) for arg in args)
            + push_local(handle_address)
            + instruction(0x2B, index, 4 * (len(args) + 1)))


def float_bits(value):
    return struct.unpack("<I", struct.pack("<f", value))[0]


root = Path(sys.argv[1])
root.mkdir(parents=True, exist_ok=True)
(root / "tone.ogg").write_bytes(Path(__file__).with_name("tone.ogg").read_bytes())
draw_plane = b"".join([
    native(66, 2, 0, 64),  # Create a plane under the root, at task ID 4.
    instruction(0x26, 0),
    native(79, 4, float_bits(16.0), float_bits(12.0), 0xFF2070C0),
    native(92, 4, 1),
])
play_tone = b"".join([
    native(935, 5, 0, 80, 1, 0),
    instruction(0x26, 8),
    native(161, 5, 100),
    native(157, 5, 1),
])
code = draw_plane + native(113) + instruction(0x26, 4) + play_tone + b"".join([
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
(root / "host.kcs").write_bytes(kcs(draw_plane + play_tone + instruction(0x3B), strings[:2]))
movie = b"".join([
    native(265, 64),
    instruction(0x26, 0),
    native(270, 0),
    with_handle(270, 0),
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
(root / "tone.lpb").write_bytes(b"LPD\0" + words(1, 32, 1, 0) + bytes(32))
(root / "tone.dbt").write_bytes(words(30, 45, 65))

model = b"".join([
    native(66, 34, 0, 64),
    instruction(0x26, 0),
    native(447, 4, 64),
    native(448, 4),
    instruction(0x3B),
])
(root / "model.kcs").write_bytes(kcs(model, [(64, b"actor")]))
ordinary_model = bytearray(b"".join([
    native(66, 54, 0, 64), instruction(0x26, 0),
    native(906, 4, 80, 1), native(906, 4, 112, 0),
    native(1027, 4, 96), instruction(0x26, 4),
    native(1028, 4), instruction(0x26, 8), native(1047, 4), native(1048, 4),
    native(910, 4, 7, 16, 20, 24),
    native(917, 4, 128, 0x80000001), native(926, 4, 144), native(917, 4, 144, 0),
    native(515), instruction(0x26, 28),
    push_local(28), instruction(0x25, 168), instruction(0x25, float_bits(0.75)),
    instruction(0x2B, 517, 12),
    push_local(28), instruction(0x25, 160), instruction(0x25, float_bits(1.25)),
    instruction(0x2B, 517, 12),
    native(911, 4, float_bits(2.0)), native(912, 4, 160, float_bits(-0.0)),
    instruction(0x25, 4) + push_local(28) + instruction(0x2B, 913, 8),
    native(914, 4, float_bits(-2.0)), native(915, 4, 168, float_bits(0.5)),
    instruction(0x25, 4) + push_local(28) + instruction(0x2B, 916, 8),
    push_local(28), instruction(0x2B, 516, 4),
    native(907, 4, 0x80000003), native(908, 4),
    native(935, 5, 0, 184, 1, 0), native(161, 5, 100), native(157, 5, 1),
    native(927, 4, 0x80000001), native(928, 4, 0), native(928, 4, 3),
    native(929, 4, 200), native(929, 4, 216), native(930, 4),
    native(920, 4, 160, 0x80000003), native(921, 4, 0),
    native(515), instruction(0x26, 28),
    instruction(0x25, 4) + push_local(28) + instruction(0x2B, 921, 8),
    push_local(28), instruction(0x25, 168), instruction(0x25, 0xFFFFFFFF),
    instruction(0x2B, 517, 12),
    push_local(28), instruction(0x25, 160), instruction(0x25, 0),
    instruction(0x2B, 517, 12),
    instruction(0x25, 4) + push_local(28) + instruction(0x2B, 921, 8),
    push_local(28), instruction(0x2B, 516, 4),
    native(932),
]))


model_attributes = bytearray(native(66, 54, 0, 64) + instruction(0x26, 0) + native(906, 4, 80, 1))
for index, values in ((8, (-7, 10, -23)), (9, (0, 0, 0))):
    model_attributes.extend(native(910, 4, index, 16, 20, 24))
    for address, expected in zip((16, 20, 24), values):
        model_attributes.extend(b"\x13\x13" + words(address) + b"\x03" + words(expected & 0xFFFFFFFF))
        failure = native(932, 0)
        model_attributes.extend(instruction(0x28, len(model_attributes) + 6 + len(failure)) + failure)
model_attributes.extend(instruction(0x3B))
(root / "model-attributes.kcs").write_bytes(kcs(model_attributes, [(64, b"actor"), (80, b"model,1,0,5")]))


def expect_model_busy(expected):
    ordinary_model.extend(native(909, 4))
    # A mismatched status reaches the invalid refresh call and fails the step.
    failure = native(932, 0)
    branch = 0x28 if expected else 0x27
    target = len(ordinary_model) + len(instruction(branch, 0)) + len(failure)
    ordinary_model.extend(instruction(branch, target) + failure)


for duration in (0, 0x80000060):
    ordinary_model.extend(native(931, 4, duration))
    expect_model_busy(False)
ordinary_model.extend(native(918, 4, 3) + native(924, 4, 1, 5))
ordinary_model.extend(native(931, 4, 20) + native(908, 4))
expect_model_busy(False)
ordinary_model.extend(native(65))
ordinary_model.extend(native(935, 5, 0, 184, 1, 0) + native(161, 5, 100) + native(157, 5, 1))
for _ in range(4):
    expect_model_busy(True)
    ordinary_model.extend(native(65))
expect_model_busy(False)
ordinary_model.extend(instruction(0x3B))
(root / "model-ordinary.kcs").write_bytes(kcs(ordinary_model, [
    (64, b"actor"), (80, b"model,1,0,5"), (96, b"greet"), (112, b"model,1,0,6,,9"),
    (128, b"5,9"), (144, b"stale"), (160, b"eye"), (168, b"mouth"),
    (184, b"tone.ogg"), (200, b"breathing"), (216, b""),
]))

(root / "actor.fes").write_bytes(br"""#DEFINE
M2PLANE actor
#OBJECT PRI DISP POS
actor 5 1 20,40
#START
m2_getconf iner_lv 0 hair
m2_setconf iner_lv \0 coat
m2_setconf reset
m2_resetview
actor load model,1,0,5
wait 1
actor load model,1,0,6,,9
actor m2body
wait 1
actor m2enable_eff 0
actor m2body 1,,3
m2_waiteff actor
actor disp 0
wait 100
""")
(root / "model.pfl").write_bytes(b"#charaname\n1\tactor\tactor.psz\n#motname\n1\t0\tstand\tface.dif\tbody.dif")
(root / "actor.psz").write_bytes(b"PSZ\0synthetic bytes")
(root / "face.dif").write_bytes(b"#include\nshared.inc\n#pattern\nsmile 1\n#attribute\n7 1 2 3\n8 -5 7 -23\n")
(root / "m2view.cnf").write_bytes(b"#screenmag\n1.5\n")
(root / "shared.inc").write_bytes(b"#dif\nsmile 0\n")
(root / "body.dif").write_bytes(b"#pattern\nbody 1\n")

window = b"".join([
    native(457),
    native(628, 0xdeadbeef),
    native(393, 3),
    native(393, 0),
    native(845),
    native(846),
    native(847),
    native(65),
    native(9, 1),
    native(65),
    native(846),
    instruction(0x3B),
])
(root / "window.kcs").write_bytes(kcs(window, []))
(root / "window-exit.kcs").write_bytes(kcs(native(9, 0) + instruction(0x3B), []))

window_notify = b"".join([
    native(629, 64, 80, 80), native(445, 96),
    native(1054),
    native(71, 32),
    native(9, 0),
    instruction(0x3B),
])
(root / "window-notify.kcs").write_bytes(kcs(window_notify, [
    (64, b"host-operation"), (80, b""), (96, b"host dialog"),
]))

cursor = b"".join([
    native(395, 64, 0, 0),
    native(71, 32),
    native(395, 80, 0, 0),
    instruction(0x3B),
])
(root / "cursor.kcs").write_bytes(kcs(cursor, [(64, b"cursor.hg2"), (80, b"")]))
# A 1x1 black 24-bit pixel. The control stream encodes one zero run of four bytes.
cursor_pixels = zlib.compress(b"")
cursor_control = zlib.compress(b"\x08\x01")
(root / "cursor.hg2").write_bytes(
    b"HG-2" + words(12, 0x25, 1, 1, 24, 0, 0, len(cursor_pixels), 0,
                    len(cursor_control), 2, 40, 0, 1, 1, 0, 0, 0, 0, 0, 0)
    + cursor_pixels + cursor_control
)

capture = b"".join([
    native(441, 1, 64, 17),
    native(65),
    native(441, 0, 64, 19),
    instruction(0x3B),
])
(root / "capture.kcs").write_bytes(kcs(capture, [(64, b"snap")]))

read_window_rectangle = b"".join([
    native(787, 0, 4, 8, 12),
    native(29, 96, 112),
    instruction(0x26, 20),
    with_handle(31, 20, 0, 4, 5),
    instruction(0x26, 24),
    with_handle(32, 20),
])
window_state = b"".join([
    native(66, 34, 0, 64),
    instruction(0x26, 0),
    native(447, 4, 64),
    native(448, 4),
    native(210, 5),
    instruction(0x26, 16),
    read_window_rectangle,
    native(65),
    read_window_rectangle,
    instruction(0x3B),
])
(root / "window-state.kcs").write_bytes(kcs(window_state, [(64, b"window-state"), (96, b"bounds"), (112, b"wr")]))
(root / "window-state.fes").write_bytes(b"#START\ngetconf 5 iswindow\nwait 100\n")

system = b"".join([
    native(11, 0, 4, 8, 12, 16, 20, 24),
    native(629, 64, 128, 144),
    native(445, 160),
    native(10, 176),
    native(1039, 192),
    native(1, 160), native(1040, 208),
    native(65),
    native(1, 224), native(403, 80, 0),
    instruction(0x3B),
])
(root / "system.kcs").write_bytes(kcs(system, [
    (64, b"%d[G0]-%d[G4]-%d[G12] %d[G16]:%d[G20]:%d[G24] (%d[G8])"),
    (128, b"--demo"), (144, b"sandbox"), (160, "猫".encode("cp932")),
    (176, "猫\\n".encode("cp932")), (192, "あ\\n".encode("utf-8")),
    (208, "あ".encode("utf-8")), (224, b"before failure"),
]))

folders = b"".join([
    native(66, 62, 0, 64), instruction(0x26, 0),
    native(1018, 4, 80, 96, 224), native(1019, 4, 224),
    native(1022, 4), instruction(0x26, 0),
    native(1021, 4, 80), native(1022, 4), instruction(0x26, 4),
    native(113), instruction(0x26, 8),
    push_local(8), instruction(0x25, 112), instruction(0x2B, 1009, 8),
    instruction(0x26, 12), native(567, 144, 164),
    instruction(0x3B),
])
(root / "folders.kcs").write_bytes(kcs(folders, [
    (64, b"share"), (80, b"example"), (96, b"message"),
    (112, b"%%save%%/probe.bmp"), (144, b"result.log"),
    (164, b"%d[G0]/%d[G4]/%d[G12]"), (224, b"%%imglib%%/attachment.bmp"),
]))

export = b"".join([
    native(66, 45, 0, 64), instruction(0x26, 0),
    native(690, 4, 80), native(691, 4), instruction(0x26, 0),
    native(567, 96, 120), instruction(0x3B),
])
(root / "export.kcs").write_bytes(kcs(export, [
    (64, b"export"), (80, b"bundle"), (96, b"export.log"), (120, b"%d[G0]"),
]))
export_content = b"synthetic archive export"
export_packed = zlib.compress(export_content)
export_dir = words(1) + b"assets".ljust(256, b"\0")
export_file = (words(0) + "猫.txt".encode("cp932").ljust(256, b"\0")
               + words(0, len(export_packed), len(export_content)) + export_packed)
(root / "bundle.pack").write_bytes(
    words(0, 12 + len(export_dir), len(export_dir)) + export_dir
    + words(0, 0, len(export_file)) + export_file
)

saves = b"".join([
    native(238, 123), instruction(0x26, 0),
    push_local(0), instruction(0x25, 9), instruction(0x25, 5), instruction(0x25, 96),
    instruction(0x2B, 244, 16), instruction(0x26, 4),
    push_local(0), instruction(0x25, 64), instruction(0x2B, 245, 8), instruction(0x26, 4),
    push_local(0), instruction(0x25, 64), instruction(0x2B, 1031, 8), instruction(0x26, 8),
    native(255, 64, 16, 20, 24, 28, 32), instruction(0x26, 12),
    native(247, 64), instruction(0x26, 36),
    with_handle(248, 36), instruction(0x26, 40),
    push_local(36), instruction(0x25, 9), instruction(0x25, 48), instruction(0x25, 5),
    instruction(0x2B, 254, 16), instruction(0x26, 44),
    native(361), native(567, 192, 208),
    native(990, 64), native(247, 64), instruction(0x26, 184),
    with_handle(248, 184), instruction(0x26, 56),
    native(10, 112), instruction(0x3B),
])
(root / "saves.kcs").write_bytes(kcs(saves, [
    (64, b"slot.css"), (96, b"hello"), (112, b"%d[G4]/%d[G8]/%d[G12]/%d[G16]/%d[G40]/%s[G48]/%d[G56]"),
    (192, b"saves.log"), (208, b"settings complete"),
]))

# Host persistence across two fresh sessions.
slot = [(64, b"host-slot.css"), (96, b"hello")]
write_slot = (native(238, 123) + instruction(0x26, 0) + push_local(0)
              + instruction(0x25, 9) + instruction(0x25, 5) + instruction(0x25, 96)
              + instruction(0x2B, 244, 16) + push_local(0) + instruction(0x25, 64)
              + instruction(0x2B, 245, 8))
(root / "host-write.kcs").write_bytes(kcs(write_slot + instruction(0x3B), slot))
read_slot = native(247, 64) + instruction(0x26, 36) + with_handle(248, 36)
fail = native(932, 0)
require_slot = instruction(0x28, len(read_slot) + len(instruction(0x28, 0)) + len(fail))
(root / "host-read.kcs").write_bytes(kcs(read_slot + require_slot + fail + instruction(0x3B), slot))

text_entry = b"".join([
    native(151, 64),
    native(65),
    native(151, 64),
    native(65),
    native(152),
    instruction(0x26, 0),
    native(153, 4),
    native(567, 96, 112),
    native(151, 128),
    native(65),
    native(152),
    instruction(0x26, 0),
    native(153, 4),
    native(567, 96, 112),
    instruction(0x3B),
])
(root / "text-entry.kcs").write_bytes(kcs(text_entry, [
    (64, "猫".encode("cp932")), (96, b"input.log"),
    (112, b"%d[G0]:%s[G4]"), (128, b""),
]))

script_messages = b"".join([
    native(1, 64), native(1040, 96), native(65),
    native(1, 128), native(1040, 160), native(1),
    instruction(0x3B),
])
(root / "script-messages.kcs").write_bytes(kcs(script_messages, [
    (64, "猫のログ".encode("cp932")), (96, "中文日志".encode("utf8")),
    (128, "失敗前".encode("cp932")), (160, "错误前".encode("utf8")),
]))

read_key = native(285, 0) + instruction(0x26, 0) + native(567, 64, 80)
(root / "bindings.kcs").write_bytes(kcs(
    read_key + native(65) + read_key + native(361) + instruction(0x3B),
    [(64, "测试.log".encode("gbk")), (80, b"%d[G0]")],
))
