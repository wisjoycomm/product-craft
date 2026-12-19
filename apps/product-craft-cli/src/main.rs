//! `product-craft-cli`: every tool as a subcommand, the MCP server, setup, doctor and headless chat.
//!
//! This file only wires the process: the command line, the two streams and Ctrl-C go to
//! `product_craft_cli::run`, and the exit code it returns is the process's. Exit codes: 0 success,
//! 1 the command failed (a structured error is printed), 2 usage error, 130 interrupted.
fn main() {
    // A program we start and leave running must not hold our caller's output pipe open (#207).
    #[cfg(windows)]
    product_craft_platform::win_handles::keep_std_handles_out_of_children();
    let _ = ctrlc::set_handler(|| {
        if product_craft_cli::Interrupt::process().signal() {
            // second Ctrl-C: leave now
            std::process::exit(130);
        }
    });
    // The binary is the one caller that owns the process's stdio, so the only one `mcp` is served to.
    let context = product_craft_cli::Context { process_stdio: true, ..Default::default() };
    let code = product_craft_cli::run_in(std::env::args_os(), &mut std::io::stdout(), &mut std::io::stderr(), context);
    std::process::exit(code);
}
