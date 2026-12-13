import re, sys
names = {}
for fn in ["PylonMFD.imports.txt", "pylon3.imports.txt"]:
    for line in open(fn):
        m = re.search(r"[0-9a-f]{4}\s+(\d+)\s+(\S+)", line)
        if m and m.group(2) != "00000000" and not m.group(1).startswith("0"):
            names[m.group(2)] = m.group(1)  # name -> ordinal (same across both files)
with open("orbiter.def", "w") as f:
    f.write("EXPORTS\n")
    for name, ordn in sorted(names.items(), key=lambda kv: int(kv[1])):
        f.write(f'"{name}"@{ordn} NONAME\n' if False else f'"{name}"@{ordn}\n')
print(len(names), "unique imports")
