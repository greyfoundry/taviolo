use std::io::Write;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut output = std::io::stdout().lock();
    serde_json::to_writer_pretty(&mut output, &taviolo_api::components_schema())?;
    writeln!(output)?;
    Ok(())
}
