"""A Python caller of json_check's shared library, through ctypes (Task G.9).

    python caller.py ../../build/json_check.dll        (Windows)
    python3 caller.py ../../build/libjson_check.so     (Linux)

Checks each status, and prints "ok"."""
import ctypes
import sys


class Bytes(ctypes.Structure):
    _fields_ = [("data", ctypes.POINTER(ctypes.c_uint8)), ("len", ctypes.c_size_t)]


lib = ctypes.CDLL(sys.argv[1])
lib.json_check_valid.argtypes = [ctypes.c_char_p, ctypes.c_size_t, ctypes.POINTER(ctypes.c_uint8)]
lib.json_check_valid.restype = ctypes.c_int32
lib.json_check_canonical.argtypes = [ctypes.c_char_p, ctypes.c_size_t, ctypes.POINTER(Bytes)]
lib.json_check_canonical.restype = ctypes.c_int32
lib.json_check_failure.restype = ctypes.c_char_p
lib.json_check_free.argtypes = [ctypes.POINTER(ctypes.c_uint8)]
lib.json_check_free.restype = None


def valid(b):
    ok = ctypes.c_uint8()
    assert lib.json_check_valid(b, len(b), ctypes.byref(ok)) == 0
    return ok.value == 1


def canonical(b):
    out = Bytes()
    status = lib.json_check_canonical(b, len(b), ctypes.byref(out))
    if status != 0:
        return status, lib.json_check_failure().decode()
    try:
        return 0, ctypes.string_at(out.data, out.len)
    finally:
        lib.json_check_free(out.data)


assert valid(b'{"b": 1, "a": [true, null]}')
assert not valid(b'{"a":}')
assert canonical('{"b": 1, "a": ["é"]}'.encode()) == (0, '{"a":["é"],"b":1}'.encode())
assert canonical(b"[1, 2") == (0, b"")
assert canonical(b" " * 4194305) == (1, "JSON_CHECK.canonical.small")
print("ok")
