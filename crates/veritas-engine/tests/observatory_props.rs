//! Property tests for the Observatory's router, in process: whatever arrives, it does not panic,
//! and it never gives an answer without the token in the path and one of its own two host names.

use std::sync::OnceLock;

use proptest::prelude::*;
use veritas_constitution::{Constitution, generate_manifest};
use veritas_engine::build_model;
use veritas_engine::observatory::Observatory;
use veritas_infer::{Limits, Model};

const TOKEN: &str = "0123456789abcdef0123456789abcdef";
const PORT: u16 = 4242;

fn model() -> &'static Model {
    static MODEL: OnceLock<Model> = OnceLock::new();
    MODEL.get_or_init(|| {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../constitution");
        let dir = tempfile::tempdir().unwrap();
        let manifest = dir.path().join("MANIFEST.sha256");
        std::fs::write(&manifest, generate_manifest(&root).unwrap()).unwrap();
        let constitution = Constitution::load(&root, &manifest).unwrap();
        build_model(&constitution, Limits::default()).unwrap()
    })
}

fn observatory() -> Observatory<'static> {
    Observatory {
        model: model(),
        version: "test".parse().unwrap(),
        state: None,
        epistemic: None,
        log: None,
        skills: None,
        library: None,
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(3000))]

    /// Arbitrary text, including control characters and broken UTF-8 repaired lossily, is answered
    /// with something and never with a panic.
    #[test]
    fn arbitrary_requests_get_an_answer(bytes in proptest::collection::vec(any::<u8>(), 0..400)) {
        let text = String::from_utf8_lossy(&bytes).into_owned();
        let _ = observatory().answer(&text, TOKEN, PORT);
    }

    /// A request that does not carry the token is never answered with content.
    #[test]
    fn nothing_without_the_token(path in "[ -~]{0,60}", extra in "[ -~]{0,40}") {
        let path = path.replace(TOKEN, "x");
        let request = format!("GET /{path} HTTP/1.1\r\nHost: 127.0.0.1:{PORT}\r\nX: {extra}\r\n\r\n");
        let reply = observatory().answer(&request, TOKEN, PORT);
        prop_assert_ne!(reply.status, 200, "{}", request);
    }

    /// With the token but a host that is not this server's, nothing is given either.
    #[test]
    fn nothing_for_a_foreign_host(host in "[a-z0-9.:-]{0,30}") {
        prop_assume!(host != format!("127.0.0.1:{PORT}") && host != format!("localhost:{PORT}"));
        let request = format!("GET /t/{TOKEN}/api/overview HTTP/1.1\r\nHost: {host}\r\n\r\n");
        let reply = observatory().answer(&request, TOKEN, PORT);
        prop_assert_ne!(reply.status, 200, "{}", request);
    }

    /// Any header that marks the request as coming from a page of another origin is refused.
    #[test]
    fn nothing_for_a_foreign_origin(origin in "[ -~]{1,40}", site in "(cross-site|same-site|[a-z-]{1,12})") {
        prop_assume!(site != "same-origin" && site != "none");
        let with_origin = format!("GET /t/{TOKEN}/api/overview HTTP/1.1\r\nHost: 127.0.0.1:{PORT}\r\nOrigin: {origin}\r\n\r\n");
        prop_assert_ne!(observatory().answer(&with_origin, TOKEN, PORT).status, 200);
        let with_site = format!("GET /t/{TOKEN}/api/overview HTTP/1.1\r\nHost: 127.0.0.1:{PORT}\r\nSec-Fetch-Site: {site}\r\n\r\n");
        prop_assert_ne!(observatory().answer(&with_site, TOKEN, PORT).status, 200);
    }

    /// Only reading verbs get an answer, whatever the rest says.
    #[test]
    fn only_reading_verbs(verb in "[A-Z]{1,10}") {
        prop_assume!(verb != "GET" && verb != "HEAD");
        let request = format!("{verb} /t/{TOKEN}/api/overview HTTP/1.1\r\nHost: 127.0.0.1:{PORT}\r\n\r\n");
        prop_assert_ne!(observatory().answer(&request, TOKEN, PORT).status, 200);
    }
}

#[test]
fn the_control_request_is_answered() {
    let request = format!("GET /t/{TOKEN}/api/overview HTTP/1.1\r\nHost: 127.0.0.1:{PORT}\r\n\r\n");
    assert_eq!(observatory().answer(&request, TOKEN, PORT).status, 200);
}
