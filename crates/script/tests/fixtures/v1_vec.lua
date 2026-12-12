-- T58 fixture: v1 vec operators; v0 .x/.y/.z field access must be unchanged.
local a = obiter.vec(1, 2, 3)
local b = obiter.vec(10, 20, 30)
local s = a + b
obiter.log(string.format("add %.0f %.0f %.0f", s.x, s.y, s.z))
local d = b - a
obiter.log(string.format("sub %.0f %.0f %.0f", d.x, d.y, d.z))
local m = a * 2
local n = 0.5 * b
obiter.log(string.format("mul %.0f %.0f %.0f %.1f %.1f %.1f",
  m.x, m.y, m.z, n.x, n.y, n.z))
obiter.log(string.format("unm %.0f %.0f %.0f", (-a).x, (-a).y, (-a).z))
obiter.log("tostring " .. tostring(a))
local ok, err = pcall(function() return a * b end)
obiter.log("vec*vec " .. tostring(ok) .. " " .. tostring(tostring(err):find("scalar") ~= nil))
-- host-provided vectors (v0 path) must keep raw fields AND gain operators
local scn = [[
BEGIN_DESC
script fixture: far-Sun vessel for vec test
END_DESC
BEGIN_ENVIRONMENT
  System Sol
  Date MJD 51544.5
END_ENVIRONMENT
BEGIN_VESSEL VEC1
  STATUS Orbit Sun 99999999000000
END_VESSEL
]]
local v = obiter.spawn(scn)[1]
local st = v:get_state()
obiter.log("fields " .. type(st.pos.x) .. " " .. type(st.pos.y) .. " " .. type(st.pos.z))
local p2 = st.pos + st.vel
local scaled = 2 * st.vel
obiter.log("hostvec " .. type(p2.x) .. " " .. type(scaled.z))
