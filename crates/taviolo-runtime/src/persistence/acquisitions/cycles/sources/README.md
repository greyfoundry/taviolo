# Source identity composition

`bindings.rs` pins an existing stable source and optional exact alias observation to an empty open discovery cycle. It shares the parent source component's operation routing, current scope/grant checks and acquisition transaction. The parent [cycle contract](../README.md#pinning-a-cycle-source) defines the SDK, retry and preservation semantics.

This directory owns the immutable cycle-source selection and its native acknowledgement checks. Stable provider identities and alias history remain in the parent `sources.rs`; interval planning and logical-item charges keep their existing owners. There is no second queue/store, source locator, credential field, discovery adapter, page/cursor or automatic dispatcher here.

An original binding remains replayable after admission, closure or alias reassignment. A first binding cannot attribute earlier work retroactively. The sibling page-observation operation uses this pinned identity through the same transaction rather than resolving a mutable name again at effect time. Provider continuation, pending interest history and automatic discovery remain separate integration work.
