# Native byte sources

The [HTTP source](http/README.md) owns bounded outbound HTTP/HTTPS networking and hands bytes to the existing native content boundary. It does not own domain state, job scheduling, persistent subscriptions or storage completion. Its blocking facade requires an owned blocking caller.

Future discovery/resolution integrations remain in the reserved [source adapter category](../adapters/sources/README.md). Discovery of logical items and acquisition of representation bytes are separate responsibilities; share transport capabilities when those integrations are implemented.
