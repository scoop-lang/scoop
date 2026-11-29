#include "verification_hmos.h"
#include <inttypes.h>
#include <limits.h>
#include <network/netstack/net_ssl/net_ssl_c.h>
#include <openssl/pem.h>
#include <stdio.h>

ScoopTlsStep scoop_tls_system_load(ScoopTlsContext *context) {
  (void)context;
  // The system resolves the app policy and trust anchors for each peer name.
  return (ScoopTlsStep){0};
}

static ScoopTlsStep failure(int64_t code, const char *message) {
  ERR_clear_error();
  return scoop_tls_work_failure(-3, 0, code, message);
}

static int encode(X509 *certificate, struct NetStack_CertBlob *blob) {
  blob->type = NETSTACK_CERT_TYPE_DER;
  int size = i2d_X509(certificate, &blob->data);
  if (size <= 0)
    return 0;
  blob->size = (uint32_t)size;
  return 1;
}

static ScoopTlsStep check_purpose(const struct NetStack_CertBlob *chain, size_t count) {
  if (!chain || count == 0)
    return failure(X509_V_ERR_UNSPECIFIED, "HMOS returned an empty verified chain");
  for (size_t i = 0; i < count; ++i) {
    if (!chain[i].data || chain[i].size > INT_MAX)
      return failure(X509_V_ERR_UNSPECIFIED, "HMOS returned an invalid certificate");
    BIO *input = BIO_new_mem_buf(chain[i].data, (int)chain[i].size);
    X509 *certificate = NULL;
    if (input && chain[i].type == NETSTACK_CERT_TYPE_DER)
      certificate = d2i_X509_bio(input, NULL);
    else if (input && chain[i].type == NETSTACK_CERT_TYPE_PEM)
      certificate = PEM_read_bio_X509(input, NULL, NULL, NULL);
    BIO_free(input);
    if (!certificate)
      return failure(X509_V_ERR_UNSPECIFIED, "cannot read HMOS verified certificate");
    // The API validates the path without selecting a TLS certificate purpose.
    int valid = X509_check_purpose(certificate, X509_PURPOSE_SSL_SERVER, i != 0);
    X509_free(certificate);
    if (valid <= 0)
      return failure(X509_V_ERR_INVALID_PURPOSE,
                     "HMOS verified certificate does not permit TLS server authentication");
  }
  return (ScoopTlsStep){0};
}

ScoopTlsStep scoop_tls_hmos_verify(ScoopTlsVerification *work, X509 *anchor) {
  size_t capacity = (size_t)sk_X509_num(work->chain) + 1;
  struct NetStack_CertBlob *input = OPENSSL_zalloc(capacity * sizeof(*input));
  struct NetStack_CertBlob ca = {0};
  struct NetStack_CertBlob *sorted = NULL;
  size_t count = 0, sorted_count = 0;
  const char *dns = X509_VERIFY_PARAM_get0_host(work->parameters, 0);
  char *ip = dns ? NULL : X509_VERIFY_PARAM_get1_ip_asc(work->parameters);
  const char *name = dns ? dns : ip;
  ScoopTlsStep result = {0};
  if (!name) {
    result = failure(X509_V_ERR_INVALID_CALL, "HMOS TLS expected peer identity is missing");
    goto done;
  }
  if (!input || !encode(work->leaf, &input[count++]))
    goto allocation;
  for (int i = 0; i < sk_X509_num(work->chain); ++i) {
    X509 *certificate = sk_X509_value(work->chain, i);
    if (X509_cmp(certificate, work->leaf) != 0 && !encode(certificate, &input[count++]))
      goto allocation;
  }
  if (anchor && !encode(anchor, &ca))
    goto allocation;
  uint32_t code = OH_NetStack_CreateAndVerifySortedCertChain(input, count, anchor ? &ca : NULL,
                                                             name, &sorted, &sorted_count);
  if (code) {
    char message[160];
    snprintf(message, sizeof(message), "HMOS system TLS trust verification failed (%" PRIu32 ")",
             code);
    result = failure(code, message);
    goto done;
  }
  result = check_purpose(sorted, sorted_count);
  if (result.error)
    goto done;
  // The native hostname check does not expose NO_PARTIAL_WILDCARDS.
  if (dns && X509_check_host(work->leaf, dns, 0, X509_VERIFY_PARAM_get_hostflags(work->parameters),
                             NULL) != 1)
    result = failure(X509_V_ERR_HOSTNAME_MISMATCH, "HMOS TLS peer name does not match");
  else if (ip && X509_check_ip_asc(work->leaf, ip, 0) != 1)
    result = failure(X509_V_ERR_IP_ADDRESS_MISMATCH, "HMOS TLS peer IP SAN does not match");
  goto done;
allocation:
  result = failure(X509_V_ERR_OUT_OF_MEM, "HMOS TLS verification input allocation failed");
done:
  OH_NetStack_FreeCertChain(sorted, sorted_count);
  if (input) {
    for (size_t i = 0; i < count; ++i)
      OPENSSL_free(input[i].data);
    OPENSSL_free(input);
  }
  OPENSSL_free(ca.data);
  OPENSSL_free(ip);
  return result;
}

ScoopTlsStep scoop_tls_verify_platform(ScoopTlsVerification *work) {
  return scoop_tls_hmos_verify(work, NULL);
}
