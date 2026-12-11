-- T26 fixture: inertial-vec burn 1e4 N along +Z for 1 s (test 3)
-- Vessel parked 1e14 m from the Sun: gravity ~1.3e-8 m/s^2 -> negligible.
local scn = [[
BEGIN_DESC
script fixture: far-Sun vessel for a clean burn test
END_DESC
BEGIN_ENVIRONMENT
  System Sol
  Date MJD 51544.5
END_ENVIRONMENT
BEGIN_VESSEL BURN1
  STATUS Orbit Sun 99999999000000
END_VESSEL
]]
local v = obiter.spawn(scn)[1]
-- duration spans past the test step (2 s > 1 s dt): the burn window is
-- half-open [t0,t1), so an RK4 stage landing exactly on t1 would sample
-- zero thrust (5/6 of dv) — keep stages strictly inside the window.
v:burn(0, 0, 10000, 2.0)
obiter.log("queued " .. v:name())
