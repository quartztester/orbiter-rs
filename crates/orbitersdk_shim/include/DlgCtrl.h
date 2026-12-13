// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
// ---------------------------------------------------------------------------
// T73 Orbitersdk shim — DlgCtrl.h compatibility alias.
// SSV pads (LC39/SLC6/VAB) #include <DlgCtrl.h> for the 2010-era pad-dialog
// vocabulary; the free functions (oapiOpenDialogEx/oapiGetDialogContext/
// oapiCloseDialog/oapiDefDialogProc + DLG_* flags) are re-declared in
// Orbitersdk.h. Upstream DlgCtrl.h ships the oapi::Dialog framework class,
// which is NOT reimplemented here (SSV pads use only the free surface).
// ---------------------------------------------------------------------------
#ifndef ORBITERSDK_SHIM_DLGCTRL_H
#define ORBITERSDK_SHIM_DLGCTRL_H
#include "Orbitersdk.h"
#endif // ORBITERSDK_SHIM_DLGCTRL_H
