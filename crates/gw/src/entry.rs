// Standalone SDK entry point. All game commands share the engine CLI.
fn main() -> ExitCode {
    let args: Vec<_> = env::args().skip(1).collect();
    match execute(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("gw: {e}");
            ExitCode::FAILURE
        }
    }
}
