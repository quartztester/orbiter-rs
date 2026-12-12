-- T58 fixture: camera surface in a headless host (no embedder wiring).
-- mode/pos must EXIST (no silent nils) and report the documented defaults.
obiter.log("mode " .. obiter.camera.mode())
local p = obiter.camera.pos()
obiter.log(string.format("pos %.1f %.1f %.1f", p.x, p.y, p.z))
obiter.camera.set_pos(obiter.vec(7, 8, 9))
local p2 = obiter.camera.pos()
obiter.log(string.format("echo %.1f %.1f %.1f", p2.x, p2.y, p2.z))
local scn = [[
BEGIN_DESC
script fixture: camera track vessel
END_DESC
BEGIN_ENVIRONMENT
  System Sol
  Date MJD 51544.5
END_ENVIRONMENT
BEGIN_VESSEL CAM1
  STATUS Orbit Sun 99999999000000
END_VESSEL
]]
local v = obiter.spawn(scn)[1]
obiter.camera.track(v)
obiter.log("tracked")
local ok = pcall(function() obiter.camera.track("not a vessel") end)
obiter.log("track bad arg -> " .. tostring(ok))
