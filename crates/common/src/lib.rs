//! Core domain types shared by every Chaos Arena crate.

#[cfg(test)]
mod tests {
    /// Keeps the workspace test run non-empty until real tests land, and checks
    /// that the lint configuration accepts `unwrap()` and `expect()` in tests.
    #[test]
    fn unwrap_and_expect_are_allowed_in_tests() {
        let digit: Option<u8> = "4".parse().ok();

        assert_eq!(digit.unwrap(), 4);
        assert_eq!(digit.expect("a single digit parses as u8"), 4);
    }
}
