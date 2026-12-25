# Policy

Owns typed behaviour profiles, bounded inheritance, effective-policy explanations and route evaluation.

The initial `resolve_parallelism` rule selects an explicit value or inherited value, then rejects zero and values above a nonzero operator ceiling. It returns a typed error, never a silently clamped value.

Full profile inheritance, revisions, explanations and runtime enforcement remain unimplemented. Custom or advanced settings cannot override grants/operator ceilings.
