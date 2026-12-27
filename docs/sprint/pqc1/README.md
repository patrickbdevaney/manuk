# PQC.1 — hybrid X25519MLKEM768 in manuk's TLS client (chrome_ver=145.0.7632.116)

Path (b): ring stays the provider; `engine/net/src/pq.rs` prepends a hybrid kx group (libcrux-ml-kem 0.0.11 + ring X25519,
RFC 10024 wire format). One `pq::install_default()` replaces the three `ring::default_provider().install_default()` sites.

Live: `cargo run -p manuk-net --example kex_trace https://pq.cloudflareresearch.com/cdn-cgi/trace` -> `kex=X25519MLKEM768` 3/3
(also www.cloudflare.com). Loopback gates (pq::tests): hybrid server negotiates X25519MLKEM768; classical-only server connects
via HelloRetryRequest to X25519; red mutant (client provider without the hybrid) never negotiates it.

ClientHello capture (`ja4.py`, local listener; manuk.txt / chrome.txt): supported_groups order matches Chrome once GREASE is
dropped: [X25519MLKEM768, x25519, secp256r1, secp384r1]. DIFFERENCES (not closed here): Chrome's key_share carries
GREASE + hybrid(1216) + x25519(32); rustls sends only the hybrid share (a classical-only server costs one HRR round trip).
JA4 manuk t13d1011h2_61a7ad8aa9b6_3fcd1a44f3e3 vs Chrome t13d1517h2_8daaf6152771_dcad5a053991 (cipher/extension sets differ
independently of PQ; JA4 was already different before this node).

## PQC.1.b — x25519 key_share alongside the hybrid
`ActiveHybrid::hybrid_component` returns the X25519 half of the hybrid share (rustls 0.23.46 already supports this; no fork).
ClientHello (manuk-b.txt): key_share=[0x11ec 1216, 0x001d 32], matching Chrome minus GREASE. Classical-only loopback server now
connects with no HelloRetryRequest (pq::tests asserts handshake_kind != FullWithHelloRetryRequest; red mutant with
hybrid_component=None fails it). Live cdn-cgi/trace kex=X25519MLKEM768 3/3. chrome_ver=145.0.7632.116.
