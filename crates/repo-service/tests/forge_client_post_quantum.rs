//! Its own test binary, so its own process: the provider the forge client installs is the
//! process default this test reads, not one another test installed first.

use repo_service::pull_requests::{ForgeApi, ForgeHttpMethod, ForgeHttpRequest, ReqwestForgeApi};
use rustls::NamedGroup;

/// The forge client's TLS offers the hybrid post-quantum key exchange X25519MLKEM768 first
/// (#1311): rustls' aws-lc-rs provider does, ring has no ML-KEM.
#[test]
fn the_forge_client_prefers_post_quantum_key_exchange() {
    // Port 1 on loopback: nothing listens there, so the request fails fast after the client
    // was built and the provider installed.
    let _ = ReqwestForgeApi::new().send(ForgeHttpRequest {
        method: ForgeHttpMethod::Get,
        url: "http://127.0.0.1:1/".to_string(),
        headers: Vec::new(),
        json_body: None,
    });

    let provider = rustls::crypto::CryptoProvider::get_default().expect("a provider");
    let groups: Vec<NamedGroup> = provider.kx_groups.iter().map(|g| g.name()).collect();
    assert_eq!(
        groups.first(),
        Some(&NamedGroup::X25519MLKEM768),
        "{groups:?}"
    );
}
