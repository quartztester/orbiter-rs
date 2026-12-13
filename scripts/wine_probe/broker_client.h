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

#endif
