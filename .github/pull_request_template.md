## What

<!-- The change, in one or two sentences. -->

## Why

<!-- The problem solved or the goal of the issue. -->

## How to test

<!-- Commands or steps a reviewer can follow, and what they should see. -->

## Checklist

<!-- Tick what you ran. Write `n/a` after a check when the code it covers did not change. -->
- [ ] `cargo fmt --all --check`
- [ ] `cargo clippy --workspace --all-targets -- -D warnings`
- [ ] `cargo nextest run --workspace`
- [ ] `cd web && npm run lint && npm test && npm run build` (when `web/` changed)
- [ ] Only the scope of the linked issue, and its acceptance criteria are met
- [ ] Conventional Commit title, no secrets in the diff

Closes #
