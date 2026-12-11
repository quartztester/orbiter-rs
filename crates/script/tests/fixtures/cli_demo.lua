-- T26 fixture: cli lua-run demo (cli test) — logs prove setup+ticks ran
local scn = [[
BEGIN_DESC
script fixture: cli demo
END_DESC
BEGIN_ENVIRONMENT
  System Sol
  Date MJD 51544.5
END_ENVIRONMENT
BEGIN_VESSEL GL-01L
  STATUS Orbit Earth 300000
END_VESSEL
]]
local v = obiter.spawn(scn)[1]
obiter.log("hello from lua: " .. v:name())
function tick(dt)
  obiter.log(string.format("tick %.0f s, mjd %.3f", dt, obiter.get_mjd()))
end
