# Test-only TLS certificates

TEST-ONLY. These files let the test server in `src/testing/tls.rs` (built only for tests and
the `test-support` feature; used by this crate's TLS tests, dekto-updates'
`src/https/tls_tests.rs` and the runner's update-source tests) run HTTPS on 127.0.0.1 and
prove the production HTTPS clients verify certificates: a client trusts the server only
when a test injects `root.der` (`Agent::with_test_root` here, `HttpsConfig::with_test_root`
in dekto-updates), and refuses it otherwise.
The private keys are public. Never trust `root.der` outside a test.

- `root.der`: a self-signed CA certificate ("Dekto test-only root"), X.509 v3, CA:true.
- `leaf.der`: the server's certificate, signed by the root, with SAN `IP:127.0.0.1` and
  extended key usage serverAuth. Both are valid until 2126, since certificate checks read
  the clock.
- `leaf.key.der`: the leaf's P-256 private key, PKCS#8 DER.
- `ca.ext`, `leaf.ext`: the extensions the commands below used.

Made once with OpenSSL 3.6.1 (`openssl` on the PATH), in this directory:

```sh
openssl ecparam -name prime256v1 -genkey -noout -out ca.key.pem
openssl req -new -key ca.key.pem -subj "/CN=Dekto test-only root" -out ca.csr
openssl x509 -req -in ca.csr -signkey ca.key.pem -days 36500 -sha256 -extfile ca.ext -out ca.pem
openssl ecparam -name prime256v1 -genkey -noout -out leaf.key.pem
openssl req -new -key leaf.key.pem -subj "/CN=127.0.0.1" -out leaf.csr
openssl x509 -req -in leaf.csr -CA ca.pem -CAkey ca.key.pem -set_serial 2 -days 36500 -sha256 -extfile leaf.ext -out leaf.pem
openssl x509 -in ca.pem -outform der -out root.der
openssl x509 -in leaf.pem -outform der -out leaf.der
openssl pkcs8 -topk8 -nocrypt -in leaf.key.pem -outform der -out leaf.key.der
rm ca.key.pem ca.csr ca.pem leaf.key.pem leaf.csr leaf.pem
```
