# Controlled HTTP source fixtures

`http_source.rs` implements owned local HTTP/TLS servers for the adjacent acquisition integration suite. Handlers emit synthetic responses, hold bodies or wait for peer closure; all accepted tasks and the runtime thread are stopped and joined. Connection counts and recorded requests support admission, cancellation and policy assertions.

These fixtures install no global trust, contact no public sources and provide no production service or performance benchmark.
