//! Cargo omits target rustflags on host build scripts during a cross-check.
//! Supply the same native self-contained linker flags only to host compilation.
use std::env;
use std::ffi::OsStr;
use std::process::{exit, Command};

fn main() {
    let mut args = env::args_os().skip(1);
    let compiler = args.next().expect("Cargo supplies rustc");
    let mut args: Vec<_> = args.collect();
    let compiling = args.iter().any(|arg| arg == OsStr::new("--crate-name"));
    let linux = args.iter().any(|arg| arg == OsStr::new("x86_64-unknown-linux-gnu") || arg == OsStr::new("--target=x86_64-unknown-linux-gnu"));
    if compiling && !linux {
        args.extend(["-C", "linker-flavor=ld", "-C", "link-self-contained=yes"].map(Into::into));
    }
    match Command::new(compiler).args(args).status() {
        Ok(status) => exit(status.code().unwrap_or(1)),
        Err(error) => { eprintln!("host rustc wrapper: {error}"); exit(1); }
    }
}
