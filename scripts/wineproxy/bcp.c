#include <windows.h>
BOOLEAN WINAPI SystemFunction036(PVOID RandomBuffer, ULONG RandomBufferLength);
__declspec(dllexport) BOOLEAN WINAPI ProcessPrng(PBYTE pbData, SIZE_T cbData)
{ return SystemFunction036(pbData, (ULONG)cbData); }
