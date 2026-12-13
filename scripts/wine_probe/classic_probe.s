# Classic-SDK-style fixture DLL for the wine probe (issue #29 tiers T1/T2).
# Hand asm because gcc emits asm() labels UNQUOTED and gas rejects the
# leading '?' of MSVC-decorated names as operand junk; quoted labels work.
# Build (in the wine32mgw container, after mkstub.sh + lld-link produced
# the stub Orbiter.exe + Orbiter.lib in the same dir):
#   i686-w64-mingw32-gcc -c classic_probe.s -o classic_probe.o
#   lld-link /MACHINE:X86 /DLL /NOENTRY /SAFESEH:NO classic_probe.o \
#       /EXPORT:probe_entry /OUT:classic_probe.dll Orbiter.lib
# lld links directly against the stub import library, so the PE32 output
# carries a real named import bound to Orbiter.exe, like a classic MSVC
# addon binds to the real host. probe_entry calls oapiGetOrbiterVersion;
# the harness builds the stub with
# MKSTUB_MAGIC='?oapiGetOrbiterVersion@@YAHXZ=<magic>' so a probe
# ret=<magic> proves the addon-to-host import thunk executed end to end.
	.text
	.globl "_probe_entry"
"_probe_entry":
	call "?oapiGetOrbiterVersion@@YAHXZ"
	ret
