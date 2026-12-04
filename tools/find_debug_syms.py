#!/usr/bin/env python3
"""Anchor-aligned lookup of debug lua_* entry points in the client image.

Reuses the eh_frame size alignment from scan_symbols.py, but anchors every
object near a known client offset instead of searching the whole image.
"""
from __future__ import annotations

import sys
from pathlib import Path

REPO = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(REPO / "tools"))
from scan_symbols import eh_functions, obj_functions, align  # noqa: E402

OBJ = REPO / "work/luau-src/build-rel/CMakeFiles/Luau.VM.dir/VM/src"


def run(obj: str, anchor: int, wanted: dict[str, str], span: int = 0x400000):
    client = eh_functions(REPO / "work/libs/libroblox.so")
    lo = anchor - span
    hi = anchor + span
    pool = [i for i, (a, sz) in enumerate(client) if lo <= a <= hi]
    ref = obj_functions(OBJ / obj)
    mapping, _ = align([client[i] for i in pool], ref)
    out = {}
    for mangled, key in wanted.items():
        if mangled in mapping:
            out[key] = mapping[mangled]
    return out, len(mapping)


def main() -> int:
    # 1) ldo.cpp anchored at the known lua_resume address
    ldo, n = run("ldo.cpp.o", 0x23c505e, {"_Z10lua_resumeP9lua_StateS0_i": "lua_resume"})
    print(f"ldo: {n} pairs, resume=0x{ldo.get('lua_resume', 0):x}  (expect 0x23c505e)")
    # 2) lapi.cpp anchored at the known lua_tolstring address
    lapi, n = run("lapi.cpp.o", 0x23c5491, {
        "_Z13lua_tolstringP9lua_StateiPm": "lua_tolstring",
        "_Z14lua_getupvalueP9lua_Stateii": "lua_getupvalue",
        "_Z14lua_setupvalueP9lua_Stateii": "lua_setupvalue",
        "_Z12lua_getfieldP9lua_StateiPKc": "lua_getfield",
        "_Z9lua_pcallP9lua_Stateiii": "lua_pcall",
        "_Z10lua_settopP9lua_Statei": "lua_settop",
        "_Z8lua_typeP9lua_State": "lua_type",
    })
    print(f"lapi: {n} pairs, tolstring=0x{lapi.get('lua_tolstring', 0):x} (expect 0x23c5491)")
    for k, v in sorted(lapi.items()):
        print(f"   {k} = 0x{v:x}")
    # 3) ldebug.cpp anchored at the same neighbourhood
    ldbg, n = run("ldebug.cpp.o", 0x23c5491, {
        "_Z11lua_getinfoP9lua_StateiPKcP9lua_Debug": "lua_getinfo",
        "_Z12lua_getlocalP9lua_Stateii": "lua_getlocal",
        "_Z12lua_setlocalP9lua_Stateii": "lua_setlocal",
        "_Z15lua_getargumentP9lua_Stateii": "lua_getargument",
    })
    print(f"ldebug: {n} pairs")
    for k, v in sorted(ldbg.items()):
        print(f"   {k} = 0x{v:x}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
