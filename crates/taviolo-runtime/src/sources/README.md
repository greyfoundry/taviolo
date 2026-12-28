# Native byte sources

The [HTTP source](http/README.md) owns bounded outbound HTTP/HTTPS networking and hands bytes to the existing native content boundary. It does not own domain state, job scheduling, persistent subscriptions or storage completion. Its blocking facade requires an owned blocking caller.

The [source adapter category](../adapters/sources/README.md) now decodes bounded supplied RSS2/Atom1 documents into logical identity, publication and representation observations. Discovery of logical items and acquisition of representation bytes remain separate responsibilities. Durable source resolution/checkpoint and owned recurring effects must reuse this transport and its existing execution authority; parsing alone starts no request.
