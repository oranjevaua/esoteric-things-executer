#!/usr/bin/env python3
"""Anchored alignment with a narrow window so the copy near a known address wins."""
from __future__ import annotations

import sys
from pathlib import Path

REPO = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(REPO / "tools"))
from scan_symbols import eh_functions, obj_functions, align  # noqa: E402

OBJ = REPO / "work/luau-src/build-rel/CMakeFiles/Luau.VM.dir/VM/src"


def run(obj: str, anchor: int, wanted: dict[str, str], span: int):
    client = eh_functions(REPO / "work/libs/libroblox.so")
    pool = [i for i, (a, sz) in enumerate(client) if anchor - span <= a <= anchor + span]
    ref = obj_functions(OBJ / obj)
    mapping, _ = align([client[i] for i in pool], ref)
    return {k: mapping[m] for m, k in wanted.items() if m in mapping}, len(mapping), len(pool)


def main() -> int:
    span = int(sys.argv[1], 0) if len(sys.argv) > 1 else 0x20000
    lapi_w = {
        "_Z13lua_tolstringP9lua_StateiPm": "lua_tolstring",
        "_Z14lua_getupvalueP9lua_Stateii": "lua_getupvalue",
        "_Z14lua_setupvalueP9lua_Stateii": "lua_setupvalue",
        "_Z12lua_getfieldP9lua_StateiPKc": "lua_getfield",
        "_Z9lua_pcallP9lua_Stateiii": "lua_pcall",
        "_Z10lua_settopP9lua_Statei": "lua_settop",
    }
    lapi, n, np = run("lapi.cpp.o", 0x23c5491, lapi_w, span)
    print(f"span=0x{span:x} lapi pairs={n} pool={np}")
    for k, v in sorted(lapi.items()):
        print(f"   {k:16s} = 0x{v:x}")
    print()
    ldo, n, np = run("ldo.cpp.o", 0x23c505e, {"_Z10lua_resumeP9lua_StateS0_i": "lua_resume"}, span)
    print(f"ldo pairs={n} pool={np} resume=0x{ldo.get('lua_resume', 0):x}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
