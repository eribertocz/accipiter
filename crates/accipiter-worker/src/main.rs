//! Binary of one worker process (EXD-1.1): it serves the main process on its standard input and
//! output, the only channel between them (EXD-1.4), until the main process closes it.

#![forbid(unsafe_code)]

use std::io::{BufReader, BufWriter};
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut input = BufReader::new(std::io::stdin().lock());
    let mut output = BufWriter::new(std::io::stdout().lock());
    let exit = accipiter_executor_duckdb::serve(&mut input, &mut output);
    ExitCode::from(exit.status())
}
