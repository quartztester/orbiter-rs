// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
// T73 — see lua/lua.h header comment. lauxlib surface VAB_lua uses.
#ifndef ORBITERSDK_SHIM_LAUXLIB_H
#define ORBITERSDK_SHIM_LAUXLIB_H
#include "lua/lua.h"

struct luaL_reg {
    const char *name;
    lua_CFunction func;
};
typedef struct luaL_reg luaL_Reg; /* upstream 5.4 tag spelling, same shape */

extern "C" {
void luaL_openlib(lua_State *L, const char *libname, const luaL_reg *l,
                  int nup);
void luaL_newmetatable(lua_State *L, const char *tname);
void luaL_getmetatable(lua_State *L, const char *tname);
void luaL_checktype(lua_State *L, int narg, int t);
int luaL_loadfile(lua_State *L, const char *filename);
}
#define luaL_dofile(L, fn) (luaL_loadfile(L, fn) || lua_pcall(L, 0, LUA_MULTRET, 0))

#endif // ORBITERSDK_SHIM_LAUXLIB_H
