//! Request ids.
//!
//! Every request handled by a service carries exactly one `x-request-id`:
//! the one it arrived with when it is usable, a freshly generated UUID
//! otherwise. The gateway is the entry point, so it is the one that generates
//! the id of a request; `tasks` and `notifier` receive it and reuse it.
//!
//! While a request is handled, its id is available to any code of the same
//! task through [`current`], so an HTTP client can forward it without the id
//! being threaded through every function in between.

use std::fmt;
use std::future::Future;

use axum::http::{HeaderMap, HeaderValue};
use uuid::Uuid;

/// Name of the header that carries the request id.
pub const REQUEST_ID_HEADER: &str = "x-request-id";

/// Longest incoming request id that is kept as is.
const MAX_REQUEST_ID_LEN: usize = 128;

tokio::task_local! {
    static CURRENT: RequestId;
}

/// The id of one request: 1 to 128 printable ASCII characters without
/// spaces, so it is safe to log and to forward.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestId(HeaderValue);

impl RequestId {
    /// Returns the id carried by `headers` when it is usable, a new one
    /// otherwise.
    pub fn from_headers(headers: &HeaderMap) -> Self {
        headers
            .get(REQUEST_ID_HEADER)
            .and_then(Self::parse)
            .unwrap_or_else(Self::generate)
    }

    /// Accepts `value` as a request id when it is 1 to 128 printable ASCII
    /// characters without spaces.
    pub fn parse(value: &HeaderValue) -> Option<Self> {
        let bytes = value.as_bytes();
        let usable = !bytes.is_empty()
            && bytes.len() <= MAX_REQUEST_ID_LEN
            && bytes.iter().all(u8::is_ascii_graphic);
        usable.then(|| Self(value.clone()))
    }

    /// Generates a new id: a random (version 4) UUID in its hyphenated form.
    pub fn generate() -> Self {
        // A hyphenated UUID is always a valid header value; the fallback only
        // exists because the conversion is fallible in general.
        let value = HeaderValue::from_str(&Uuid::new_v4().to_string())
            .unwrap_or_else(|_| HeaderValue::from_static("00000000-0000-0000-0000-000000000000"));
        Self(value)
    }

    /// The id as text.
    pub fn as_str(&self) -> &str {
        // Always succeeds: an id only holds printable ASCII.
        self.0.to_str().unwrap_or_default()
    }

    /// The id as the value of the `x-request-id` header.
    pub fn header_value(&self) -> HeaderValue {
        self.0.clone()
    }
}

impl fmt::Display for RequestId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Returns the id of the request the current task is handling, or `None`
/// outside a request.
pub fn current() -> Option<RequestId> {
    CURRENT.try_with(Clone::clone).ok()
}

/// Runs `future` as the handling of the request `id`: [`current`] returns
/// `id` anywhere inside it.
pub async fn scope<F: Future>(id: RequestId, future: F) -> F::Output {
    CURRENT.scope(id, future).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(value: &'static [u8]) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(REQUEST_ID_HEADER, HeaderValue::from_bytes(value).unwrap());
        headers
    }

    #[test]
    fn generated_ids_are_distinct_version_4_uuids() {
        let first = RequestId::generate();
        let second = RequestId::generate();

        let parsed = Uuid::parse_str(first.as_str()).unwrap();
        assert_eq!(parsed.get_version_num(), 4);
        assert_ne!(first, second);
        assert_eq!(RequestId::parse(&first.header_value()), Some(first));
    }

    #[test]
    fn printable_ids_up_to_the_length_limit_are_kept() {
        for value in ["abc-123", "01HZX3KQ9T/trace:4bf92f3577b34da6"] {
            let id = RequestId::parse(&HeaderValue::from_static(value)).unwrap();
            assert_eq!(id.as_str(), value);
            assert_eq!(id.to_string(), value);
            assert_eq!(id.header_value(), value);
        }
        let longest = HeaderValue::from_str(&"a".repeat(MAX_REQUEST_ID_LEN)).unwrap();
        assert!(RequestId::parse(&longest).is_some());
    }

    #[test]
    fn empty_oversized_or_non_printable_ids_are_refused() {
        assert_eq!(RequestId::parse(&HeaderValue::from_static("")), None);
        assert_eq!(
            RequestId::parse(&HeaderValue::from_static("two words")),
            None
        );
        let too_long = HeaderValue::from_str(&"a".repeat(MAX_REQUEST_ID_LEN + 1)).unwrap();
        assert_eq!(RequestId::parse(&too_long), None);
        let opaque = HeaderValue::from_bytes(b"caf\xe9").unwrap();
        assert_eq!(RequestId::parse(&opaque), None);
    }

    #[test]
    fn the_incoming_id_is_used_when_it_is_usable_and_replaced_otherwise() {
        assert_eq!(
            RequestId::from_headers(&headers(b"abc-123")).as_str(),
            "abc-123"
        );

        for unusable in [HeaderMap::new(), headers(b"two words"), headers(b"caf\xe9")] {
            let id = RequestId::from_headers(&unusable);
            assert!(Uuid::parse_str(id.as_str()).is_ok(), "{id}");
        }
    }

    #[tokio::test]
    async fn the_current_id_is_only_known_inside_the_scope_of_a_request() {
        let id = RequestId::generate();

        assert_eq!(current(), None);
        let seen = scope(id.clone(), async {
            // Still known after the task was suspended.
            tokio::task::yield_now().await;
            current()
        })
        .await;
        assert_eq!(seen, Some(id));
        assert_eq!(current(), None);
    }
}
