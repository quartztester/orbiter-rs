-- T26 fixture: spawn inline scn text; vessel free-falls under gravity (test 2)
scn = [[
BEGIN_DESC
script fixture: one vessel in a 300 km Earth orbit
END_DESC
BEGIN_ENVIRONMENT
  System Sol
  Date MJD 51544.5
END_ENVIRONMENT
BEGIN_VESSEL LUA1
  STATUS Orbit Earth 300000
END_VESSEL
]]
local vs = obiter.spawn(scn)
obiter.log("spawned " .. tostring(#vs) .. " " .. vs[1]:name())
