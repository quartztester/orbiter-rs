-- T26 fixture: sandbox probe (test 6) — every dangerous global must be nil
obiter.log(table.concat({
  type(os), type(io), type(require), type(load),
  type(loadfile), type(dofile), type(debug), type(package),
}, ","))
