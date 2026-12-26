# API v1 models

Initial draft response models for a future first public API major:

- `Capabilities`: represented API major and open capability-name list.
- `Problem`: standard `type` member with title/status and code/request-id extensions.

Serde tolerates additive response fields while rejecting missing required fields and invalid representations. Semantic version/status/text validation and request authority belong to actual runtime operations. These DTOs are not request commands or evidence of implemented endpoints. Compatibility review is required before stability is promised.
