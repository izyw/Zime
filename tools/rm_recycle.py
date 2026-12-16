"""把文件/目录移入回收站（SHFileOperationW，FOF_ALLOWUNDO），不直接删除。
用法：python tools/rm_recycle.py <路径> [路径...]

注意：ctypes 在 Windows x64 下对 SHFILEOPSTRUCTW 的自动对齐不对（算出来 56 字节，
真实 64 字节），必须显式写 padding，否则 SHFileOperationW 报 124 (DE_INVALIDFILES)。
"""
import ctypes
import os
import sys
from ctypes import wintypes


class SHFILEOPSTRUCTW(ctypes.Structure):
    _fields_ = [
        ("hwnd", wintypes.HWND),                    # 0
        ("wFunc", wintypes.UINT),                   # 8
        ("_pad1", ctypes.c_uint32),                 # 12
        ("pFrom", wintypes.LPCWSTR),                # 16
        ("pTo", wintypes.LPCWSTR),                  # 24
        ("fFlags", ctypes.c_ushort),                # 32
        ("_pad2", ctypes.c_ushort),                 # 34
        ("fAnyOperationsAborted", wintypes.BOOL),   # 36
        ("_pad3", ctypes.c_uint64),                 # 40
        ("hNameMappings", ctypes.c_void_p),         # 48
        ("lpszProgressTitle", wintypes.LPCWSTR),    # 56
    ]


assert ctypes.sizeof(SHFILEOPSTRUCTW) == 64, ctypes.sizeof(SHFILEOPSTRUCTW)

FO_DELETE = 3
FOF_FLAGS = 0x40 | 0x10 | 0x4 | 0x400  # ALLOWUNDO | NOCONFIRMATION | SILENT | NOERRORUI


def recycle(path: str) -> bool:
    path = os.path.abspath(path)
    if not os.path.exists(path):
        print("跳过（不存在）:", path)
        return True
    shell32 = ctypes.windll.shell32
    buf = ctypes.create_unicode_buffer(path + "\0")  # 末尾再加自动 NUL = 双 NUL
    op = SHFILEOPSTRUCTW()
    op.hwnd = None
    op.wFunc = FO_DELETE
    op.pFrom = ctypes.cast(buf, wintypes.LPCWSTR)
    op.pTo = None
    op.fFlags = FOF_FLAGS
    rc = shell32.SHFileOperationW(ctypes.byref(op))
    ok = rc == 0 and not op.fAnyOperationsAborted
    print(("已移入回收站: " if ok else f"失败(rc={rc}): ") + path)
    return ok


if __name__ == "__main__":
    if len(sys.argv) < 2:
        print("用法: python tools/rm_recycle.py <路径> [路径...]")
        sys.exit(2)
    good = True
    for a in sys.argv[1:]:
        good = recycle(a) and good
    sys.exit(0 if good else 1)
