//! The services of the target application.

use serde::{Deserialize, Serialize};

use crate::wire::wire_names;

/// A service of the target application running in the `arena` namespace.
///
/// These are the three instrumented services that Red can attack, that Blue
/// can inspect and act on, and that the SLO series describe. Requests flow
/// `gateway → tasks → notifier`.
///
/// In JSON: `"gateway"`, `"tasks"` or `"notifier"`. The name is also the
/// Kubernetes deployment name and the value of the `service` metric label.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum Service {
    /// Public entry point; proxies `/api/tasks` to `tasks`.
    Gateway,
    /// Task API backed by PostgreSQL; calls `notifier` when a task is created.
    Tasks,
    /// Receives events from `tasks` and simulates a notification.
    Notifier,
}

wire_names!(Service as "service" {
    Gateway => "gateway",
    Tasks => "tasks",
    Notifier => "notifier",
});

#[cfg(test)]
mod tests {
    use super::Service;
    use crate::testing::assert_wire_names;

    #[test]
    fn wire_names() {
        assert_wire_names(&Service::ALL, &["gateway", "tasks", "notifier"]);
    }
}
