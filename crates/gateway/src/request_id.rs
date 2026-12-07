//! Request id propagation.
//!
//! Every request that goes through the gateway carries exactly one
//! `x-request-id` header from here on: the one the client sent when it is
//! usable, a freshly generated UUID otherwise. The same value is set on the
//! response, whoever produced it (the upstream, the proxy or the router).

use axum::extract::Request;
use axum::http::HeaderValue;
use axum::middleware::Next;
use axum::response::Response;
use uuid::Uuid;

/// Name of the header that carries the request id.
pub const REQUEST_ID_HEADER: &str = "x-request-id";

/// Longest client-supplied request id that is kept as is.
const MAX_REQUEST_ID_LEN: usize = 128;

/// Middleware that makes sure the request and its response carry the same
/// request id.
pub(crate) async fn propagate(mut request: Request, next: Next) -> Response {
    let id = request
        .headers()
        .get(REQUEST_ID_HEADER)
        .filter(|value| is_usable(value))
        .cloned()
        .unwrap_or_else(generate);
    request.headers_mut().insert(REQUEST_ID_HEADER, id.clone());

    let mut response = next.run(request).await;
    response.headers_mut().insert(REQUEST_ID_HEADER, id);
    response
}

/// A client-supplied id is kept when it is 1 to 128 printable ASCII
/// characters without spaces, so it is safe to log and to forward.
fn is_usable(value: &HeaderValue) -> bool {
    let bytes = value.as_bytes();
    !bytes.is_empty() && bytes.len() <= MAX_REQUEST_ID_LEN && bytes.iter().all(u8::is_ascii_graphic)
}

/// Generates a new request id: a random (version 4) UUID in its hyphenated form.
fn generate() -> HeaderValue {
    // A hyphenated UUID is always a valid header value; the fallback only
    // exists because the conversion is fallible in general.
    HeaderValue::from_str(&Uuid::new_v4().to_string())
        .unwrap_or_else(|_| HeaderValue::from_static("00000000-0000-0000-0000-000000000000"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_ids_are_distinct_version_4_uuids() {
        let first = generate();
        let second = generate();

        let parsed = Uuid::parse_str(first.to_str().unwrap()).unwrap();
        assert_eq!(parsed.get_version_num(), 4);
        assert_ne!(first, second);
        assert!(is_usable(&first));
    }

    #[test]
    fn printable_ids_up_to_the_length_limit_are_usable() {
        assert!(is_usable(&HeaderValue::from_static("abc-123")));
        assert!(is_usable(&HeaderValue::from_static(
            "01HZX3KQ9T/trace:4bf92f3577b34da6"
        )));
        let longest = HeaderValue::from_str(&"a".repeat(MAX_REQUEST_ID_LEN)).unwrap();
        assert!(is_usable(&longest));
    }

    #[test]
    fn empty_oversized_or_non_printable_ids_are_not_usable() {
        assert!(!is_usable(&HeaderValue::from_static("")));
        assert!(!is_usable(&HeaderValue::from_static("two words")));
        let too_long = HeaderValue::from_str(&"a".repeat(MAX_REQUEST_ID_LEN + 1)).unwrap();
        assert!(!is_usable(&too_long));
        let opaque = HeaderValue::from_bytes(b"caf\xe9").unwrap();
        assert!(!is_usable(&opaque));
    }
}
