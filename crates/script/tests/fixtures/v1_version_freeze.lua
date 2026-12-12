-- T58 fixture: version constants + read-only freeze of obiter/camera.
obiter.log("ver " .. obiter.LUA_VERSION .. " " .. tostring(obiter.LUA_VERSION_NUM))
obiter.log("pkg " .. type(obiter.OBITER_VERSION))
local ok1, e1 = pcall(function() obiter.hacked = 1 end)          -- new key
local ok2, e2 = pcall(function() obiter.LUA_VERSION = "Lua 9" end) -- existing key
local ok3, e3 = pcall(function() obiter.camera.mode = nil end)     -- camera
local ro = function(e) return tostring(e):find("read%-only") ~= nil end
obiter.log(string.format("%s %s %s %s %s %s",
  tostring(ok1), ro(e1), tostring(ok2), ro(e2), tostring(ok3), ro(e3)))
obiter.log("still " .. obiter.LUA_VERSION)
obiter.log("mt hidden " .. tostring(getmetatable(obiter)))
