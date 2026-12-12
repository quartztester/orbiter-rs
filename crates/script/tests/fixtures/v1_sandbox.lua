-- T58 fixture: the v1 surfaces must not re-open the sandbox.
obiter.log(table.concat({
  type(os), type(io), type(require), type(load),
  type(loadfile), type(dofile), type(debug), type(package),
  type(string), type(math), type(table), type(coroutine),
  tostring(obiter.camera ~= nil),
  tostring(type(obiter.vec(1, 2, 3)) == "table"),
  tostring(type(obiter.task) == "function"),
  tostring(type(obiter.sleep) == "function"),
  tostring(type(os) == "nil" and type(io) == "nil" and type(load) == "nil"
    and type(require) == "nil"),
}, ","))
