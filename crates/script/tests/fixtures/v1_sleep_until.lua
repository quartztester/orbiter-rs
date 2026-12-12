-- T58 fixture: sleep_until on an absolute MJD target.
obiter.set_mjd(52000)
obiter.task(function()
  obiter.sleep_until(52000.5)
  obiter.log("woke " .. string.format("%.4f", obiter.get_mjd()))
end)
-- warp past the wake target: scheduler stays frozen during warp (upstream
-- oapiWarpToTime skips script frames); the task runs on the NEXT step.
obiter.warp(86400)
obiter.log("warped " .. string.format("%.4f", obiter.get_mjd()))
