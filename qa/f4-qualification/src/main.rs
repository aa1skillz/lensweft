//! f4q: seed and end-to-end benchmark driver for the F4 / PR #88 qualification of the
//! Format 5 production-port candidate (crates/lensweft-queue/src/format5).
mod bench;
mod trace;

use std::env;

fn main() {
    if std::env::var("F4D_SQLITE_MEMSTATUS").is_ok() || std::env::var("F4D_PROFILE").is_ok() {
        // The production profile sets SQLITE_CONFIG_MEMSTATUS=0 before any connection.
        if !lensweft_queue::format5::relaudit::tune_process() {
            eprintln!("F4D_SQLITE_MEMSTATUS: setting not applied");
            std::process::exit(2);
        }
    }
    let args: Vec<String> = env::args().collect();
    if args.len() < 2 {
        eprintln!("usage: f4q <bench command> ...");
        std::process::exit(2);
    }
    bench::main(&args);
}
