-- T58 fixture: two tasks must interleave DETERMINISTICALLY (MJD-driven,
-- registration-order tie-break). Expected log with dt=1 s steps from J2000:
-- A1 runs eagerly at registration; A2/B1 wake together at +1 s (A wins the
-- tie, seq 0 < 1); A3 wakes at +3 s.
obiter.task(function()
  obiter.log("A1")
  obiter.sleep(1)
  obiter.log("A2")
  obiter.sleep(2)
  obiter.log("A3")
end)
obiter.task(function()
  obiter.sleep(1)
  obiter.log("B1")
end)
obiter.log("registered")
