"""Patch built icyteru-blood.exe:
1. Set PE Optional Header Subsystem to 2 (WINDOWS_GUI) so no CMD window opens.
2. Embed blood/assets/icon.ico as RT_ICON + RT_GROUP_ICON ID 1 so pkg/ui's
   LoadImageW(..., MAKEINTRESOURCEW(1), IMAGE_ICON, ...) shows the app icon
   on the taskbar, Alt-Tab, title bar, and Explorer.
"""
import ctypes
from ctypes import wintypes
import pathlib
import struct
import sys

RT_ICON = 3
RT_GROUP_ICON = 14
LANG_EN_US = 1033


def patch_subsystem(exe_path: pathlib.Path) -> None:
    b = bytearray(exe_path.read_bytes())
    assert b[:2] == b"MZ", "Not a PE file (missing MZ)"
    off = struct.unpack_from("<I", b, 0x3C)[0]
    assert b[off : off + 4] == b"PE\x00\x00", "Not a PE file (missing PE)"
    magic = struct.unpack_from("<H", b, off + 24)[0]
    assert magic == 0x20B, f"Expected PE32+ (0x20B), got {hex(magic)}"
    sub = struct.unpack_from("<H", b, off + 92)[0]
    struct.pack_into("<H", b, off + 92, 2)
    struct.pack_into("<I", b, off + 88, 0)
    exe_path.write_bytes(b)
    print(f"Patched PE Subsystem: {sub} -> 2 (WINDOWS_GUI)")


def embed_icon(exe_path: pathlib.Path, ico_path: pathlib.Path) -> None:
    ico = ico_path.read_bytes()
    reserved, img_type, count = struct.unpack_from("<HHH", ico, 0)
    assert reserved == 0 and img_type == 1 and count > 0, "Invalid .ico header"

    k32 = ctypes.windll.kernel32
    k32.BeginUpdateResourceW.argtypes = [wintypes.LPCWSTR, wintypes.BOOL]
    k32.BeginUpdateResourceW.restype = wintypes.HANDLE
    k32.UpdateResourceW.argtypes = [
        wintypes.HANDLE,
        ctypes.c_void_p,
        ctypes.c_void_p,
        wintypes.WORD,
        wintypes.LPVOID,
        wintypes.DWORD,
    ]
    k32.UpdateResourceW.restype = wintypes.BOOL
    k32.EndUpdateResourceW.argtypes = [wintypes.HANDLE, wintypes.BOOL]
    k32.EndUpdateResourceW.restype = wintypes.BOOL
    k32.LoadLibraryExW.argtypes = [wintypes.LPCWSTR, wintypes.HANDLE, wintypes.DWORD]
    k32.LoadLibraryExW.restype = wintypes.HMODULE
    k32.EnumResourceNamesW.argtypes = [wintypes.HMODULE, ctypes.c_void_p, ctypes.c_void_p, wintypes.LPARAM]
    k32.EnumResourceNamesW.restype = wintypes.BOOL
    k32.FreeLibrary.argtypes = [wintypes.HMODULE]
    k32.FreeLibrary.restype = wintypes.BOOL

    handle = k32.BeginUpdateResourceW(str(exe_path), False)
    if not handle:
        raise OSError(f"BeginUpdateResourceW failed (err={ctypes.GetLastError()})")

    grp = bytearray(struct.pack("<HHH", 0, 1, count))
    for i in range(count):
        base = 6 + i * 16
        w, h, color_count, rsv, planes, bit_count, bytes_in_res, img_offset = (
            struct.unpack_from("<BBBBHHII", ico, base)
        )
        icon_id = i + 1
        img_data = ico[img_offset : img_offset + bytes_in_res]
        buf = ctypes.create_string_buffer(img_data, len(img_data))
        ok = k32.UpdateResourceW(
            handle,
            ctypes.c_void_p(RT_ICON),
            ctypes.c_void_p(icon_id),
            LANG_EN_US,
            buf,
            len(img_data),
        )
        if not ok:
            k32.EndUpdateResourceW(handle, True)
            raise OSError(f"UpdateResourceW RT_ICON {icon_id} failed (err={ctypes.GetLastError()})")
        planes = planes or 1
        bit_count = bit_count or 32
        grp += struct.pack("<BBBBHHIH", w, h, color_count, rsv, planes, bit_count, bytes_in_res, icon_id)

    grp_buf = ctypes.create_string_buffer(bytes(grp), len(grp))
    ok = k32.UpdateResourceW(
        handle,
        ctypes.c_void_p(RT_GROUP_ICON),
        ctypes.c_void_p(1),
        LANG_EN_US,
        grp_buf,
        len(grp),
    )
    if not ok:
        k32.EndUpdateResourceW(handle, True)
        raise OSError(f"UpdateResourceW RT_GROUP_ICON 1 failed (err={ctypes.GetLastError()})")

    if not k32.EndUpdateResourceW(handle, False):
        raise OSError(f"EndUpdateResourceW failed (err={ctypes.GetLastError()})")

    # Verify RT_GROUP_ICON 1 is embedded using 64-bit safe types.
    hmod = k32.LoadLibraryExW(str(exe_path), None, 0x2)
    if not hmod:
        raise OSError(f"LoadLibraryExW verify failed (err={ctypes.GetLastError()})")
    found = []

    ENUMPROC = ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HMODULE, ctypes.c_void_p, ctypes.c_void_p, wintypes.LPARAM)

    @ENUMPROC
    def cb(_h, _t, rname, _lp):
        if rname is not None and rname < 0x10000:
            found.append(int(rname))
        elif rname is not None:
            found.append(ctypes.wstring_at(rname))
        return True

    k32.EnumResourceNamesW(hmod, ctypes.c_void_p(RT_GROUP_ICON), ctypes.cast(cb, ctypes.c_void_p), 0)
    k32.FreeLibrary(hmod)
    assert 1 in found, f"Expected RT_GROUP_ICON ID 1 after embed, found: {found}"
    print(f"Embedded {count} icon frames as RT_GROUP_ICON {found}")


def main() -> None:
    if len(sys.argv) != 3:
        sys.exit("usage: patch_pe.py <exe> <ico>")
    exe = pathlib.Path(sys.argv[1]).resolve()
    ico = pathlib.Path(sys.argv[2]).resolve()
    patch_subsystem(exe)
    embed_icon(exe, ico)


if __name__ == "__main__":
    main()
