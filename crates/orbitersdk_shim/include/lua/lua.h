// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
// ---------------------------------------------------------------------------
// T73 Orbitersdk shim — minimal lua.h stand-in (VAB/VAB_lua.cpp only).
// SSV bundles no Lua and the vendored 2024 SDK headers are Lua 5.4 (SSV
// code targets the 5.0/5.1 API: luaL_openlib/luaL_reg). Compile-only
// re-declaration of the handful of symbols VAB_lua uses, after the
// Vector.h/DrawAPI.h precedent (see LICENSE-PROVENANCE.md); no upstream
// Lua file is copied. Bodies never run: VAB .so linking would need a real
// liblua, which the shim host does not ship (warn-stub model).
// ---------------------------------------------------------------------------
#ifndef ORBITERSDK_SHIM_LUA_H
#define ORBITERSDK_SHIM_LUA_H

struct lua_State;
typedef double lua_Number;
typedef long long lua_Integer;
typedef int (*lua_CFunction)(lua_State *);

#define LUA_TNONE (-1)
#define LUA_TNIL 0
#define LUA_TBOOLEAN 1
#define LUA_TLIGHTUSERDATA 2
#define LUA_TNUMBER 3
#define LUA_TSTRING 4
#define LUA_TTABLE 5
#define LUA_TFUNCTION 6
#define LUA_TUSERDATA 7
#define LUA_MULTRET (-1)

extern "C" {
int lua_gettop(lua_State *L);
void lua_settop(lua_State *L, int idx);
void lua_pushvalue(lua_State *L, int idx);
void lua_pushnumber(lua_State *L, lua_Number n);
void lua_pushinteger(lua_State *L, lua_Integer n);
void lua_pushstring(lua_State *L, const char *s);
void lua_pushboolean(lua_State *L, int b);
void lua_settable(lua_State *L, int idx);
void lua_setmetatable(lua_State *L, int objindex);
int lua_isnil(lua_State *L, int idx);
lua_Number lua_tonumber(lua_State *L, int idx);
void *lua_touserdata(lua_State *L, int idx);
int lua_pcall(lua_State *L, int nargs, int nresults, int errfunc);
int lua_load(lua_State *L, void *(*reader)(lua_State *, void *, size_t *),
             void *data, const char *chunkname);
}
#define lua_pop(L, n) lua_settop(L, -(n)-1)

#endif // ORBITERSDK_SHIM_LUA_H
