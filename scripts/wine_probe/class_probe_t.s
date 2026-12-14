/* Issue #33 tier-2 thiscall import thunks (hand asm; broker_probe_thunks.s
 * rules apply: quoted labels for decorated names, tail-jmp only here).
 * The C side declares these __attribute__((thiscall)) (proven in
 * class_probe.c's m0_impl): gcc i386 puts `this` in ECX and pushes the
 * declared stack args, so the thunk is a bare name-binding jmp and the
 * frame the brokered stub sees is byte-identical to a native MSVC call
 * site (callee pops the DECLARED args only: GetMass/GetEmptyMass/
 * GetClassNameA ret, SetEmptyMass ret $8 — this never sits on the stack).
 * lld's implib exposes no plain-name binding usable from gas (measured),
 * hence the explicit thunks; bkvt_addr takes the __imp__ slot.          */
    .text
    .globl _vm_getmass
_vm_getmass:
    jmp "?GetMass@VESSEL@@QBENXZ"
    .globl _vm_getempty
_vm_getempty:
    jmp "?GetEmptyMass@VESSEL@@QBENXZ"
    .globl _vm_classname
_vm_classname:
    jmp "?GetClassNameA@VESSEL@@QBEPADXZ"
    .globl _vm_setempty
_vm_setempty:
    jmp "?SetEmptyMass@VESSEL@@QBEXN@Z"
    .globl _bp_focus
_bp_focus:
    jmp "?oapiGetFocusObject@@YAPAXXZ"
