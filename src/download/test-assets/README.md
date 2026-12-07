# Loopback TLS test identity

The DER certificate and PKCS#8 private key are public test fixtures for bandwidth_tests.rs. The self-signed certificate names localhost. Tests add it only to their own client trust configuration, or use it as an untrusted upstream proxy identity. Nothing installs it in a system trust store or embeds it in a production build.

The key has no production use. Regenerate both files together with a 2048-bit RSA key and a self-signed SHA-256 certificate whose subject alternative name is localhost.
