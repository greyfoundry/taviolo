use std::io::Write;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let arguments = std::env::args().skip(1).collect::<Vec<_>>();
    let queue = match arguments.as_slice() {
        [mode] if mode == "session" => false,
        [mode] if mode == "http-queue" => true,
        _ => {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "choose exactly one composition: session or http-queue",
            )
            .into());
        }
    };
    let mut output = std::io::stdout().lock();
    serde_json::to_writer_pretty(&mut output, &taviolo_api::browser_service_schema(queue))?;
    writeln!(output)?;
    Ok(())
}
