# Owned feed transport contracts

Owned loopback HTTP, TLS and IPv6 fixtures exercise the existing shared worker with exact native feed-run ownership. Tests distinguish complete bounded observations, explicit continuation, source cooldowns, stopped failures, cancellation and retained uncertainty from transfer jobs and stored assets.

`original_observation_host.rs` covers exact existing-run SDK consumption on owned
loopback fixtures: cold resume of a later original while an earlier run stays
ready, completed receipt replay after later configuration heads and reopen,
missing/pending/stopped/invalid-retry/current-grant refusal before claims, and
repeated capacity deferral preserving the existing live lease. It checks no
unexpected requests or admission charges and retains acknowledged owner shutdown.
