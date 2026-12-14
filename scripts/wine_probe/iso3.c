/* per-RPC bisect fixtures: one brokered class call per entry (kept as the
 * tier-2 bisection probe: if vessel_entry dies, run these to find WHICH
 * member/stub fails). Thunks = class_probe_t.s; thiscall = native shape. */
#include <windows.h>
extern void *bp_focus(void);
extern double __attribute__((thiscall)) vm_getmass(void *self);
extern double __attribute__((thiscall)) vm_getempty(void *self);
extern char *__attribute__((thiscall)) vm_classname(void *self);
extern void __attribute__((thiscall)) vm_setempty(void *self, double v);

__declspec(dllexport) int r_focus(void) { return (int)(size_t)bp_focus(); }
__declspec(dllexport) int r_mass(void)
{
    void *h = bp_focus();
    return (int)(double)vm_getmass(h);
}
__declspec(dllexport) int r_mass2(void)
{
    void *h = bp_focus();
    double a = vm_getmass(h);
    double b = vm_getmass(h);
    return (int)(a + b);
}
__declspec(dllexport) int r_name(void)
{
    void *h = bp_focus();
    return (int)(size_t)vm_classname(h);
}
__declspec(dllexport) int r_set(void)
{
    void *h = bp_focus();
    vm_setempty(h, 777.25);
    return (int)(size_t)h;
}
__declspec(dllexport) int r_setget(void)
{
    void *h = bp_focus();
    vm_setempty(h, 777.25);
    return (int)(double)vm_getempty(h);
}
