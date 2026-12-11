-- T26 fixture: setup + tick ordering proof (test 1)
obiter.log("setup")
function tick(dt)
  obiter.log("tick " .. tostring(dt))
end
