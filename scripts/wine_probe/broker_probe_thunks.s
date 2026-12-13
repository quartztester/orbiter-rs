/* Decorated-name import thunks for broker_probe.c (issue #32). Hand asm:
 * gcc emits asm-label names UNQUOTED and gas chokes on the leading '?' of
 * MSVC decoration (same trap as classic_probe.s documents). Each bp_* shim
 * is a TAIL jmp (not call+ret — an extra return address would shift every
 * stack argument one dword and the callee reads garbage) to the real
 * Orbiter.exe import; lld binds the quoted name from Orbiter.exe.lib. */
    .text
    .globl _bp_version
_bp_version:
    jmp "?oapiGetOrbiterVersion@@YAHXZ"
    .globl _bp_simtime
_bp_simtime:
    jmp "?oapiGetSimTime@@YANXZ"
    .globl _bp_focus
_bp_focus:
    jmp "?oapiGetFocusObject@@YAPAXXZ"
    .globl _bp_name
_bp_name:
    jmp "?oapiGetObjectName@@YAXPAXPADH@Z"
