#ifndef SCOOP_TLS_VERIFICATION_HMOS_H
#define SCOOP_TLS_VERIFICATION_HMOS_H

#include "system.h"

ScoopTlsStep scoop_tls_hmos_verify(ScoopTlsVerification *work, X509 *anchor);

#endif
