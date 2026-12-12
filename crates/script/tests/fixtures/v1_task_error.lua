-- T58 fixture: a task body that errors after sleeping must surface from step.
obiter.task(function()
  obiter.sleep(1)
  error("task boom")
end)
obiter.log("armed")
