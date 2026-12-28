# Native pending transaction fixtures

Owned temporary stores exercise the real pending lifecycle on caller-held SQLite transactions. Window selection, cycle closure, native receipt and stopped attempt commit or roll back together. Ignored/rejected writes and a real deferred commit failure preserve the original running attempt without a false positive result. These fixtures create no network request or production effect.
