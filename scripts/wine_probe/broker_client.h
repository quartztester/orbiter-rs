/* Shared dispatcher used by genbroker.py's generated wrappers (issue #32).
 * Binary packet protocol, little-endian, over TCP 127.0.0.1 (port from
 * $ORBITER_BROKER_PORT, default 49712):
 *   request: u32 ordinal | u32 payload_len | payload (n*4 scalar slots)
 *   reply:   u32 reply_len | reply (0/4/8 scalar bytes or raw string bytes)
 */
#ifndef BROKER_CLIENT_H
#define BROKER_CLIENT_H

unsigned int bk_call(unsigned int ordinal, unsigned int nslots,
                     const unsigned int *slots);
double bk_retd(void);
float bk_retf(void);
void bk_name_call(unsigned int ordinal, unsigned int handle,
                  unsigned int bufcap, char *buf);
unsigned int bk_putd(unsigned int *slot, double v);
unsigned int bk_putf(unsigned int *slot, float v);
/* tier D (issue #33): class-member RPC. Payload is the uniform frame
 * [this, stack args...] built by the generated thiscall thunks; the RPC id
 * already carries the class-bit, so bk_class_call is bk_call in disguise
 * (kept separate for readability + future per-class routing). */
unsigned int bk_class_call(unsigned int sid, const unsigned int *frame,
                           unsigned int nslots);
/* f64 from the last reply (8 raw bytes; NOT the u32 bk_call returned) */
double bk_reply_d(void);
/* NUL-terminated static buffer with the last reply bytes (char* returns) */
const char *bk_reply_ptr(void);
/* MFDMODESPEC capture: client-side reads `nbytes` from the addon's spec
 * (same wine process) and forwards raw; host parses, answers u32 mode id. */
unsigned int bk_spec_call(unsigned int sid, unsigned int spec,
                          unsigned int nbytes);

#endif
