use std::io::Write;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let arguments = std::env::args().skip(1).collect::<Vec<_>>();
    let document = match arguments.as_slice() {
        [mode] if mode == "session" => taviolo_api::browser_service_schema(false),
        [mode] if mode == "http-queue" => taviolo_api::browser_service_schema(true),
        [mode] if mode == "http-queue-control" => taviolo_api::browser_control_service_schema(),
        [mode] if mode == "http-queue-admission" => taviolo_api::browser_admission_service_schema(),
        _ => {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "choose exactly one composition: session, http-queue, http-queue-control or http-queue-admission",
            )
            .into());
        }
    };
    let mut output = std::io::stdout().lock();
    serde_json::to_writer_pretty(&mut output, &document)?;
    writeln!(output)?;
    Ok(())
}
