# Calendar source ownership SDK contracts

The parent `calendar_source_ownership.rs` is the integration test entry point.
Its static includes keep one test executable and the original case names while
separating fixture setup, ownership contracts and transaction outcomes.

- `fixtures.rs` creates disposable owned scopes, interests and retained UTC schedules.
- `contracts.rs` checks the three source families, cold replay, current grants and immutable ownership boundaries.
- `transactions.rs` checks statement rollback, uncertain commit recovery and scope after reopen with the real store owner.

The fixtures initialize no source key and start no HTTP service. Synthetic SQL
faults exercise the existing held transaction and acknowledged shutdown. These
contracts reserve metadata; they do not select configurations, advance a
reserved calendar, create work or certify a network API or physical platform.
