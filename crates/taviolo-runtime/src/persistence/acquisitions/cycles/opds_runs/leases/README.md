# Native source-run lease transitions

The backend applies the existing core job state machine to typed OPDS2 run handles. Native owner, execution incarnation and attempt generation are separate fences. Current scope and administrative enable apply to new claims and renewal; resolving the original private configuration requires the original key. Missing keys never create replacement keys or consume an attempt.

The shared source-capacity query counts active attempts from both typed source families, including feed pending work. Cancellation and uncertain or expired attempts keep their reservation. Explicit reconciliation retires known undispatched work, or prior-owner work after bounded recovery. Its complete failure/retry tuple is immutable: an original retry returns its original retirement receipt before any later generation and cannot retire that later work. This foundation accepts no successful result or network dispatch evidence.
